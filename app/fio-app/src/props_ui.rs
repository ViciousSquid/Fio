//! The property editor's panel (`editor/property_editor.py`'s
//! `PropertyEditor`): the Properties tab of the Properties dock.
//!
//! A page is built from the object when it is selected or changes (its row
//! revision), not every frame; what a control does is sent as an editor
//! command, so it is undoable. The model is `fio_app::props`.
//!
//! The page as Python's: Name (purple), the ID button showing the UUID,
//! "Targeted by:" (green), then the tabs. A brush: General (Brush Type:
//! Shader, Lock, the six behaviours, which exclude each other as
//! `brush_kinds` says), then the tabs its kinds have. An entity: General
//! (its class's primary properties; Python calls it
//! "Properties", the dock's name), Advanced, I/O.

use crate::App;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind};
use fio_app::props::{self, BrushTab, Row};
use fio_editor::Command;
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use fio_world::{Kind, ObjectRef};

const NAME_BORDER: Color32 = Color32::from_rgb(0x8B, 0x5A, 0xC2);
const NAME_FOCUS: Color32 = Color32::from_rgb(0xA8, 0x75, 0xD6);
/// The Name row's banner, past the row above and below.
const BANNER_PAD: f32 = 5.0;
const NAME_FILL: Color32 = Color32::from_rgb(0x3c, 0x3f, 0x41);
const UUID_FILL: Color32 = Color32::from_rgb(0x6C, 0x3B, 0xAA);
const TARGET_TEXT: Color32 = Color32::from_rgb(0x00, 0xFF, 0x00);
const TARGET_FILL: Color32 = Color32::from_rgb(0x1a, 0x3d, 0x1a);
const TARGET_BORDER: Color32 = Color32::from_rgb(0x00, 0xAA, 0x00);
const TAB_FILL: Color32 = Color32::from_rgb(0x42, 0x5f, 0x5d);
const TAB_HOVER: Color32 = Color32::from_rgb(0x5a, 0x7a, 0x82);
const TAB_BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
const GROUP_TITLE_FILL: Color32 = Color32::from_rgb(0x2b, 0x3d, 0x3b);
const BOX_OFF: Color32 = Color32::from_rgb(0x42, 0x5f, 0x5d);
const BOX_DISABLED: Color32 = Color32::from_rgb(0x2e, 0x38, 0x37);
const TEXT_DISABLED: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);

/// The page on show.
#[derive(Default)]
pub(crate) struct Page {
    target: Option<(ObjectRef, u32)>,
    name: String,
    uuid: String,
    show_id: bool,
    targeted: String,
    /// A brush's working copy (an entity's properties): the kind tabs' and
    /// groups' controls write it, and what
    /// differs from `base` is sent once the mouse is up and no field is
    /// being typed in.
    pub(crate) brush: Option<Map>,
    /// The brush as last sent (or as the page was built).
    base: Option<Map>,
    /// The brush's kind tabs, beside their titles in `tabs`.
    kinds: Vec<BrushTab>,
    pub(crate) form: crate::forms_ui::FormState,
    curve: bool,
    /// "Light volume" was ticked: the brush is to be replaced by one.
    to_light_volume: bool,
    /// The type token of an entity.
    kind: String,
    tabs: Vec<&'static str>,
    tab: &'static str,
    /// Rows by tab title (an entity's General / Advanced; a brush's kind
    /// tabs), and "Other Properties" under an entity's General tab.
    rows: Vec<(&'static str, Vec<Row>)>,
    other: Vec<Row>,
    other_open: bool,
    /// The I/O tab (`crate::io_ui`), built with the page.
    io: crate::io_ui::IoTab,
    /// An entity's own tabs after General (a Prop's Collision, Animation),
    /// with their fields.
    thing_tabs: Vec<(&'static str, &'static [fio_app::forms::Field])>,
    /// The tab to show when the page is next built (a kind just made).
    next_tab: Option<&'static str>,
}

/// What the page's controls asked for this frame.
enum Edit {
    Prop(String, Value),
    /// Element `.1` of list `.0`, typed: the object gets the whole list
    /// `.2`; the rest of the selection only that element.
    Component(String, usize, Value),
    Record(String, Map, Option<&'static str>),
    /// A Prop's edit (`update_object_prop`, once per key its handler
    /// writes): the object's properties become `record` (`changed` keys
    /// set, some `removed`); `keys` go on to the rest of the selection by
    /// `forms::share`'s rules (`component`: only that element was typed;
    /// `collection`: a Collection control made it).
    Shared {
        record: Map,
        changed: Vec<String>,
        removed: bool,
        keys: Vec<(String, Value)>,
        component: Option<(String, usize)>,
        collection: bool,
    },
    /// A brush's edit whose keys do not all go alike: it becomes `record`;
    /// `keys` go on to the selected brushes that have them, `colour` to all
    /// that take one.
    Keys {
        label: String,
        record: Map,
        keys: Vec<(String, Value)>,
        colour: Option<Value>,
    },
    Refused(String),
}

impl Page {
    /// It is the page of a LogicSwap.
    fn is_swap(&self) -> bool {
        self.target.is_some() && matches!(self.kind.as_str(), "logic_swap" | "logicswap")
    }

    /// Its tabs stand beside the name on a page `wide` enough: what is below
    /// has the height.
    fn tabs_beside(&self, wide: f32) -> bool {
        wide >= 900.0 && self.is_swap()
    }
}

impl App {
    /// The Properties tab.
    /// The Properties tab shows the page of a LogicSwap.
    pub(crate) fn swap_in_front(&self) -> bool {
        self.page.is_swap() && !(self.ui.nav.tab || self.ui.curves.tab || self.ui.console_tab)
    }

    pub(crate) fn property_page(&mut self, ui: &mut egui::Ui) {
        // Down to here is seen, before anything is scrolled.
        self.page.form.swap.seen_to = ui.cursor().min.y + ui.clip_rect().height();
        let focus_free = ui.ctx().memory(|m| m.focused().is_none());
        self.refresh_page(focus_free);
        let Some((o, _)) = self.page.target else {
            if self.terrain_page(ui) {
                return;
            }
            ui.label(if self.ed.selection.is_empty() {
                "Nothing selected"
            } else {
                "?"
            });
            return;
        };
        // In Play the page only shows, live values and all.
        let playing = self.playing();
        if playing {
            let live = self.live_state(o);
            if live != self.page.form.live {
                self.page.form.live = live;
                self.page.form.bufs.retain(|k, _| !k.starts_with("kv:"));
            }
        }
        let mut edits = Vec::new();
        if playing {
            ui.add_enabled_ui(false, |ui| self.page_header(ui, &mut edits));
        } else {
            self.page_header(ui, &mut edits);
        }
        // A clip / nodraw brush or a collision piece: its section above the
        // tabs (`_add_solid_tool_section`).
        let mut solid = None;
        if matches!(o, ObjectRef::Brush(_)) {
            if let Some(b) = self.page.brush.take() {
                solid = if playing {
                    None
                } else {
                    self.solid_tool_section(ui, &b)
                };
                self.page.brush = Some(b);
            }
        }
        ui.add_space(4.0);
        if !self.page.tabs_beside(ui.available_width()) {
            self.page_tabs(ui);
        }
        if playing {
            ui.disable();
        }
        ui.add_space(6.0);
        let tab = self.page.tab;
        // A Prop's Collision rows, as its working copy has it now.
        if let (ObjectRef::Thing(h), true) = (
            o,
            matches!(
                props::class_of(&self.page.kind),
                props::Class::Prop | props::Class::PropPhysics
            ),
        ) {
            if let Some(p) = self.page.brush.take() {
                self.page.form.collision = self.collision_rows(h, &p);
                self.page.brush = Some(p);
            }
        }
        if let (ObjectRef::Thing(h), "logic_swap" | "logicswap") = (o, self.page.kind.as_str()) {
            self.swap_page(h);
        }
        if self.page.form.primary_start {
            self.page.form.play_with = self.play_with_page();
        }
        self.page.form.previewing = self.ui.previews.of(o);
        // Only while a key door is on show: the first Prop that opens it.
        self.page.form.key = match o {
            ObjectRef::Brush(h) if tab == "Door" => self.key_of_door(h).map(|(_, said)| said),
            _ => None,
        };
        self.page.form.eye = matches!(o, ObjectRef::Thing(h) if self.ui.previews.eye == Some(h));
        self.page.form.through = matches!(o, ObjectRef::Thing(h) if self.seen_through() == Some(h));
        self.page.form.cycle_at = self.beside_3d(ui.ctx(), crate::forms_ui::CYCLE_SIZE);
        match (o, tab) {
            (ObjectRef::Brush(_), "General") => {
                self.general_tab(ui, &mut edits);
                if let (true, ObjectRef::Brush(h)) =
                    (std::mem::take(&mut self.page.to_light_volume), o)
                {
                    return self.light_volume_from_brush(h);
                }
                self.mirror_rows(ui, o);
                self.gui_rows(ui, o);
            }
            (ObjectRef::Brush(_), _) if tab != "I/O" => {
                let kind = self
                    .page
                    .tabs
                    .iter()
                    .position(|t| *t == tab)
                    .and_then(|i| self.page.kinds.get(i).copied());
                if let (Some(kind), Some(b)) = (kind, self.page.brush.as_mut()) {
                    if let Some(fields) = fio_app::forms::tab_fields(kind, b) {
                        for why in crate::forms_ui::draw(ui, tab, fields, b, &mut self.page.form) {
                            edits.push(Edit::Refused(why));
                        }
                    }
                }
            }
            (_, "I/O") => {
                for e in crate::io_ui::draw(ui, &mut self.page.io, &self.ed.world) {
                    match e {
                        crate::io_ui::IoEdit::Enabled(on) => {
                            edits.push(Edit::Prop("io_enabled".into(), Value::Bool(on)))
                        }
                        crate::io_ui::IoEdit::Apply(c) => self.cmds.push(c),
                    }
                }
            }
            (ObjectRef::Thing(_), _) if self.page.thing_tabs.iter().any(|(t, _)| *t == tab) => {
                let fields = self
                    .page
                    .thing_tabs
                    .iter()
                    .find(|(t, _)| *t == tab)
                    .map(|(_, f)| *f)
                    .unwrap_or(&[]);
                if let Some(p) = self.page.brush.as_mut() {
                    crate::forms_ui::draw(ui, tab, fields, p, &mut self.page.form);
                }
            }
            _ => {
                let before = fio_app::forms::thing_before(&self.page.kind);
                if tab == "General" && !before.is_empty() {
                    if let Some(p) = self.page.brush.as_mut() {
                        crate::forms_ui::draw(ui, "before", before, p, &mut self.page.form);
                    }
                }
                let prop = matches!(
                    props::class_of(&self.page.kind),
                    props::Class::Prop | props::Class::PropPhysics
                );
                if tab == "General" && prop {
                    if let Some(p) = self.page.brush.as_mut() {
                        crate::forms_ui::draw(
                            ui,
                            "category",
                            fio_app::setting_rows::PROP_CATEGORY,
                            p,
                            &mut self.page.form,
                        );
                    }
                }
                let mut rows = std::mem::take(&mut self.page.rows);
                if let Some((_, r)) = rows.iter_mut().find(|(t, _)| *t == tab) {
                    // A row a dedicated widget draws splits the form there.
                    let mut rest: &mut [props::Row] = r;
                    let mut part = 0;
                    while !rest.is_empty() {
                        let at = rest.iter().position(|row| {
                            fio_app::forms::row_fields(&self.page.kind, row.key()).is_some()
                        });
                        let (head, tail) = rest.split_at_mut(at.unwrap_or(rest.len()));
                        if !head.is_empty() {
                            form(ui, ("rows", tab, part), head, &mut edits);
                        }
                        part += 1;
                        let Some((widget, tail)) = tail.split_first_mut() else {
                            break;
                        };
                        if let (Some(fields), Some(p)) = (
                            fio_app::forms::row_fields(&self.page.kind, widget.key()),
                            self.page.brush.as_mut(),
                        ) {
                            crate::forms_ui::draw(
                                ui,
                                &format!("row{part}"),
                                fields,
                                p,
                                &mut self.page.form,
                            );
                        }
                        rest = tail;
                    }
                }
                self.page.rows = rows;
                let groups = fio_app::forms::thing_groups(&self.page.kind);
                if tab == "General" && !groups.is_empty() {
                    if let Some(p) = self.page.brush.as_mut() {
                        crate::forms_ui::draw(ui, "groups", groups, p, &mut self.page.form);
                    }
                }
                if tab == "General" {
                    self.gui_rows(ui, o);
                }
                if tab == "General" && !self.page.other.is_empty() {
                    ui.add_space(8.0);
                    let n = self.page.other.len();
                    let open = self.page.other_open;
                    if disclosure(ui, &format!("Other Properties ({n})"), open).clicked() {
                        self.page.other_open = !open;
                    }
                    if self.page.other_open {
                        let mut other = std::mem::take(&mut self.page.other);
                        form(ui, "other", &mut other, &mut edits);
                        self.page.other = other;
                    }
                }
            }
        }
        if let Some(what) = self.page.form.preview.take() {
            self.toggle_preview(o, what);
        }
        if let (true, ObjectRef::Brush(h)) = (std::mem::take(&mut self.page.form.key_action), o) {
            if let Some((prop, _)) = self.key_of_door(h) {
                self.edit(Command::Select(vec![ObjectRef::Thing(prop)]));
            }
        }
        if let ObjectRef::Thing(h) = o {
            self.swap_page_done(h);
            if let Some(on) = self.page.form.eye_action.take() {
                self.ui.previews.eye = on.then_some(h);
            }
            if std::mem::take(&mut self.page.form.through_action) {
                self.look_through(h);
            }
            if let Some(what) = self.page.form.flames_action.take() {
                self.flames_action(h, what);
                self.page.target = None;
            }
        }
        // "Refresh Live Values": what Play has now.
        if std::mem::take(&mut self.page.form.refresh) {
            self.page.form.live = self.live_state(o);
            self.page.form.bufs.retain(|k, _| !k.starts_with("kv:"));
        }
        // The Persistent box: for all of the store, whatever this one says
        // of itself.
        if let Some(on) = self.page.form.persist.take() {
            self.apply_edits(o, vec![Edit::Prop("persistent".into(), Value::Bool(on))]);
        }
        // The Primary box: its own step (`_make_primary_start`).
        if std::mem::take(&mut self.page.form.make_primary) {
            if let ObjectRef::Thing(h) = o {
                self.cmds.push(Command::MakePrimaryStart(h));
            }
        }
        // "Select ->": the portal of that name.
        if let Some(name) = self.page.form.select.take() {
            let w = &self.ed.world;
            let found = w.things.of_kind(Kind::Portal).find(|&r| {
                !name.is_empty()
                    && w.things.props[r].get("name").map(py_str).as_deref() == Some(name.as_str())
            });
            if let Some(r) = found {
                self.cmds
                    .push(Command::Select(vec![ObjectRef::Thing(w.things.handle(r))]));
            }
        }
        // The working copy's changes, once a gesture has ended.
        let idle =
            !ui.input(|i| i.pointer.any_down()) && ui.ctx().memory(|m| m.focused().is_none());
        if idle {
            if let (Some(w), Some(base)) = (&self.page.brush, &self.page.base) {
                if w != base {
                    // Several keys of an entity at once (an Effect's Type sets
                    // its size too) go to the rest of the selection key by key.
                    let several = matches!(changes(base, w), Edit::Record(..));
                    let prop = matches!(o, ObjectRef::Thing(_))
                        && (several
                            || matches!(
                                props::class_of(&self.page.kind),
                                props::Class::Prop | props::Class::PropPhysics
                            ));
                    let e = if prop {
                        let changed: Vec<String> = w
                            .iter()
                            .filter(|(k, v)| base.get(k.as_str()) != Some(*v))
                            .map(|(k, _)| k.to_string())
                            .collect();
                        let component = self
                            .page
                            .form
                            .component
                            .filter(|(k, _)| changed.iter().any(|c| c == k))
                            .map(|(k, i)| (k.to_string(), i));
                        Edit::Shared {
                            record: w.clone(),
                            removed: base.iter().any(|(k, _)| !w.contains_key(k.as_str())),
                            keys: fio_app::forms::shared_keys(base, w, &self.page.form.own),
                            changed,
                            component,
                            collection: self.page.form.collection,
                        }
                    } else if let Some(e) = brush_keys(base, w, &self.page.form.own)
                        .filter(|_| matches!(o, ObjectRef::Brush(_)))
                    {
                        e
                    } else {
                        let mut e = changes(base, w);
                        if let (Edit::Prop(key, value), Some((k, i))) =
                            (&e, self.page.form.component)
                        {
                            if key == k {
                                e = Edit::Component(key.clone(), i, value.clone());
                            }
                        }
                        e
                    };
                    edits.push(e);
                    self.page.base = Some(w.clone());
                }
            }
            self.page.form.component = None;
            self.page.form.collection = false;
            self.page.form.own.clear();
        }
        use crate::collision_ui::SolidAction;
        let mut piece = None;
        match solid {
            Some(SolidAction::Blocks(list)) => edits.push(Edit::Prop(
                fio_geometry::kinds::CLIP_FILTERS_KEY.into(),
                list,
            )),
            Some(SolidAction::Piece(owner, action)) => piece = Some((owner, action)),
            Some(SolidAction::SelectModel(owner)) => self
                .cmds
                .push(Command::Select(vec![ObjectRef::Thing(owner)])),
            None => {}
        }
        self.apply_edits(o, edits);
        // Show, Edit, Save, Discard: after the page's own edits.
        if let (ObjectRef::Thing(h), Some(action)) = (o, self.page.form.collision_action.take()) {
            self.collision_action(h, action);
        }
        if let Some((owner, action)) = piece {
            self.collision_action(owner, action);
        }
    }

    /// Build the page again when the primary object, or its row, changed
    /// (not while a field is being typed in, unless the object changed).
    fn refresh_page(&mut self, focus_free: bool) {
        let rev_of = |app: &App, o: ObjectRef| match o {
            ObjectRef::Brush(h) => app
                .ed
                .world
                .brushes
                .row(h)
                .map(|r| app.ed.world.brushes.revision[r]),
            ObjectRef::Thing(h) => app
                .ed
                .world
                .things
                .row(h)
                .map(|r| app.ed.world.things.revision[r]),
        };
        let target = self.ed.primary().and_then(|o| Some((o, rev_of(self, o)?)));
        let new_object = target.map(|t| t.0) != self.page.target.map(|t| t.0);
        if new_object && target.is_some() && !self.playing() {
            // Python's panel fills an entity's defaults when it shows it.
            self.edit_now(Command::ShowInPanel);
        }
        if target == self.page.target || (!new_object && !focus_free) {
            return;
        }
        let live = target.and_then(|(o, _)| self.live_state(o));
        let target = target.and_then(|(o, _)| Some((o, rev_of(self, o)?)));
        let keep_tab = !new_object;
        let mut page = Page {
            target,
            show_id: self.page.show_id && keep_tab,
            other_open: self.page.other_open,
            ..Default::default()
        };
        page.form.live = live;
        match target {
            None => {}
            Some((o @ ObjectRef::Brush(h), _)) => {
                let w = &self.ed.world;
                let r = w.brushes.row(h).unwrap();
                let b = w.brushes.records[r].clone();
                page.name = b.get("name").map(py_str).unwrap_or_default();
                page.uuid = w.brushes.ids[r].to_string();
                page.curve = fio_geometry::patch::is_curve(&b);
                page.form.hurt_before = self.page.form.hurt_before.filter(|_| keep_tab);
                let tabs = props::brush_tabs(&b);
                page.tabs = tabs.iter().map(|t| t.title()).collect();
                if tabs
                    .iter()
                    .any(|t| matches!(t, BrushTab::Trigger | BrushTab::Mover))
                {
                    page.form.path_nodes = fio_app::forms::path_nodes(w);
                }
                page.kinds = tabs;
                if page.kinds.contains(&BrushTab::Io) {
                    page.io = crate::io_ui::IoTab::build(w, o);
                }
                page.base = Some(b.clone());
                page.brush = Some(b);
                page.targeted = targeted_text(self.targets.sources(&mut self.ed.world, o));
            }
            Some((o @ ObjectRef::Thing(h), _)) => {
                let w = &self.ed.world;
                let r = w.things.row(h).unwrap();
                let p = &w.things.props[r];
                let kind = w.things.kind[r].to_string();
                page.name = p.get("name").map(py_str).unwrap_or_default();
                page.uuid = w.things.ids[r].to_string();
                // Python titles this tab "Properties", the dock's own name: never twice.
                page.tabs.push("General");
                let class = props::class_of(&kind);
                // A Prop's dedicated rows stand for its serialized fields:
                // none of them is listed flat.
                let mut rows = if matches!(class, props::Class::Prop | props::Class::PropPhysics) {
                    Vec::new()
                } else {
                    props::thing_rows(&kind, p, Some(props::primary_properties(&kind)))
                };
                // Drawn above the rows (the Monster Type and Variant pair ...).
                let before = fio_app::forms::thing_before(&kind);
                let mut above = Vec::new();
                fio_app::forms::keys_of(before, &mut above);
                rows.retain(|r| !above.contains(&r.key()));
                page.rows.push(("General", rows));
                page.thing_tabs = fio_app::forms::thing_tabs(&kind, p);
                page.tabs.extend(page.thing_tabs.iter().map(|(t, _)| *t));
                // The working copy the class's fields edit.
                page.form.thing = true;
                page.form.own_name = page.name.clone();
                let at = w.things.pos[r];
                page.form.pos = [at.x, at.y, at.z];
                page.form.root = self.root.clone();
                if keep_tab {
                    page.form.revealed = std::mem::take(&mut self.page.form.revealed);
                    page.form.customise = self.page.form.customise.take();
                }
                if !fio_app::forms::thing_groups(&kind).is_empty() || !before.is_empty() {
                    page.form.lists = fio_app::forms::Lists::of(
                        w,
                        &self.root,
                        class == props::Class::LogicCamera,
                    );
                    if class == props::Class::Monster {
                        page.form.lists.meshes = self
                            .nav_doc()
                            .meshes
                            .iter()
                            .map(|m| (m.id.clone(), m.name.clone()))
                            .collect();
                    }
                    if class == props::Class::LogicSpawner {
                        page.form.lists.places = fio_app::forms::Lists::places(w);
                    }
                }
                page.form.flames = self
                    .ed
                    .fire_spawner(h)
                    .and_then(|s| w.things.row(s))
                    .map(|r| {
                        let p = &w.things.props[r];
                        let fire = p
                            .get("spawn_properties")
                            .and_then(|v| v.get("fire_texture"))
                            .map(py_str);
                        (
                            p.get("name").map(py_str).unwrap_or_default(),
                            fire.unwrap_or_default(),
                        )
                    });
                page.form.primary_start = self.ed.primary_start() == Some(h);
                page.form.hd_sky = page.form.primary_start.then(|| {
                    let mut set = fio_json::Map::new();
                    for (k, v) in self.ed.hd_sky_properties() {
                        set.insert(k, v);
                    }
                    (set, self.ed.sky_image_path())
                });
                if props::token(&kind) == "decal" {
                    page.form.lists.fonts = fio_app::forms::font_names_cached(&self.root);
                }
                if class == props::Class::LogicState {
                    page.form.persistent = props::same_store(w, h)
                        .iter()
                        .any(|&(_, on)| on == Some(true));
                }
                if class == props::Class::Portal {
                    page.form.portals = (w.things.of_kind(Kind::Portal))
                        .filter(|&o| o != r)
                        .map(|o| {
                            w.things.props[o]
                                .get("name")
                                .map(py_str)
                                .unwrap_or_default()
                        })
                        .collect();
                }
                page.base = Some(p.clone());
                page.brush = Some(p.clone());
                let ported = (props::token(&kind) == "effect"
                    || !fio_app::forms::thing_groups(&kind).is_empty())
                    && !props::has_unported_groups(class);
                if !ported
                    && (props::has_unported_groups(class)
                        || props::primary_properties(&kind).is_empty())
                {
                    let mut grouped = Vec::new();
                    fio_app::forms::keys_of(fio_app::forms::thing_groups(&kind), &mut grouped);
                    fio_app::forms::keys_of(before, &mut grouped);
                    for (_, fields) in &page.thing_tabs {
                        fio_app::forms::keys_of(fields, &mut grouped);
                    }
                    page.other = props::other_rows(&kind, p);
                    page.other.retain(|r| !grouped.contains(&r.key()));
                }
                let adv = props::advanced_properties(&kind);
                if !adv.is_empty() {
                    let rows = props::thing_rows(&kind, p, Some(adv));
                    if !rows.is_empty() {
                        page.tabs.push("Advanced");
                        page.rows.push(("Advanced", rows));
                    }
                }
                // `etype in IO_REGISTRY`.
                let etype = fio_logic::manager::entity_type_for_io(
                    Some(fio_logic::manager::EntityKind::Thing),
                    Some(p),
                    None,
                );
                if !etype.is_empty() && io_registry().is_registered_type(&etype) {
                    page.tabs.push("I/O");
                    page.io = crate::io_ui::IoTab::build(w, o);
                }
                page.kind = kind;
                page.targeted = targeted_text(self.targets.sources(&mut self.ed.world, o));
            }
        }
        page.tab = if keep_tab && page.tabs.contains(&self.page.tab) {
            self.page.tab
        } else {
            page.tabs.first().copied().unwrap_or("")
        };
        if let Some(t) = self.page.next_tab.take().filter(|t| page.tabs.contains(t)) {
            page.tab = t;
        }
        page.io.keep_from(std::mem::take(&mut self.page.io));
        self.page = page;
    }

    /// Name, the ID button and the UUID it shows, "Targeted by:".
    fn page_header(&mut self, ui: &mut egui::Ui, edits: &mut Vec<Edit>) {
        let width = ui.available_width();
        let label_w = 86.0;
        // The row is a banner: darker, from side to side of the page (owner).
        let banner = ui.painter().add(egui::Shape::Noop);
        ui.add_space(BANNER_PAD);
        let row = ui.horizontal(|ui| {
            ui.add_sized(
                vec2(label_w, 26.0),
                egui::Label::new(
                    egui::RichText::new("Name:")
                        .strong()
                        .color(Color32::from_gray(0xe0)),
                ),
            );
            let id = ui.make_persistent_id("page-name");
            let focused = ui.memory(|m| m.has_focus(id));
            let beside = self.page.tabs_beside(width);
            let tabs_w = if beside { width * 0.6 } else { 0.0 };
            let field_w = (width - label_w - 32.0 - 16.0 - tabs_w).max(60.0);
            let edit = egui::TextEdit::singleline(&mut self.page.name)
                .id(id)
                .hint_text("Enter name...")
                .text_color(Color32::WHITE)
                .background_color(if focused {
                    Color32::from_rgb(0x7B, 0x4A, 0xB9)
                } else {
                    NAME_FILL
                })
                .desired_width(field_w);
            let r = ui.add(edit);
            ui.painter().rect_stroke(
                r.rect,
                0.0,
                Stroke::new(2.0, if focused { NAME_FOCUS } else { NAME_BORDER }),
                StrokeKind::Inside,
            );
            if r.lost_focus() {
                edits.push(Edit::Prop(
                    "name".into(),
                    Value::Str(self.page.name.clone()),
                ));
            }
            let (br, b) = ui.allocate_exact_size(vec2(32.0, r.rect.height()), Sense::click());
            let fill = if b.is_pointer_button_down_on() {
                Color32::from_rgb(0x5A, 0x2E, 0x96)
            } else if b.hovered() {
                Color32::from_rgb(0x7B, 0x4A, 0xB9)
            } else {
                NAME_FILL
            };
            ui.painter().rect_filled(br, 0.0, fill);
            ui.painter().rect_stroke(
                br,
                0.0,
                Stroke::new(2.0, if b.hovered() { NAME_FOCUS } else { NAME_BORDER }),
                StrokeKind::Inside,
            );
            ui.painter().text(
                br.center(),
                Align2::CENTER_CENTER,
                "ID",
                crate::qt::font(ui),
                Color32::WHITE,
            );
            if b.on_hover_text("Show/hide UUID").clicked() {
                self.page.show_id = !self.page.show_id;
            }
            if beside {
                ui.add_space(14.0);
                self.page_tabs(ui);
            }
        });
        let across = egui::Rect::from_x_y_ranges(
            row.response.rect.left() - BANNER_PAD..=ui.clip_rect().right(),
            row.response.rect.expand(BANNER_PAD).y_range(),
        );
        ui.painter().set(
            banner,
            egui::Shape::rect_filled(across, 0.0, Color32::from_black_alpha(75)),
        );
        ui.add_space(BANNER_PAD);
        if self.page.show_id {
            ui.horizontal(|ui| {
                ui.add_sized(
                    vec2(label_w, 26.0),
                    egui::Label::new(
                        egui::RichText::new("UUID:")
                            .strong()
                            .color(Color32::from_gray(0xe0)),
                    ),
                );
                let mut text = self.page.uuid.clone();
                let r = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .font(FontId::monospace(13.0))
                        .text_color(Color32::WHITE)
                        .background_color(UUID_FILL)
                        .margin(vec2(6.0, 6.0))
                        .desired_width((width - label_w - 12.0).max(60.0)),
                );
                ui.painter().rect_stroke(
                    r.rect,
                    0.0,
                    Stroke::new(2.0, NAME_BORDER),
                    StrokeKind::Inside,
                );
            });
        }
        if !self.page.targeted.is_empty() {
            ui.horizontal(|ui| {
                ui.add_sized(vec2(label_w, 22.0), egui::Label::new("Targeted by:"));
                let text = egui::RichText::new(&self.page.targeted)
                    .strong()
                    .color(TARGET_TEXT);
                egui::Frame::NONE
                    .fill(TARGET_FILL)
                    .stroke(Stroke::new(1.0, TARGET_BORDER))
                    .inner_margin(2.0)
                    .show(ui, |ui| {
                        ui.set_max_width((width - label_w - 16.0).max(60.0));
                        ui.add(egui::Label::new(text).wrap());
                    });
            });
        }
    }

    /// The page's tab bar (`_Style.TAB_BAR`).
    fn page_tabs(&mut self, ui: &mut egui::Ui) {
        let f = crate::qt::font(ui);
        let h = crate::qt::tab_height(ui);
        let avail = ui.available_width();
        let mut x = 0.0;
        let tabs = self.page.tabs.clone();
        let (strip, _) = ui.allocate_exact_size(vec2(avail, h), Sense::hover());
        for t in tabs {
            let w = crate::qt::text_width(ui, t, &f) + 20.0;
            let r = Rect::from_min_size(pos2(strip.min.x + x, strip.min.y), vec2(w, h));
            let resp = ui.interact(r, ui.make_persistent_id(("page-tab", t)), Sense::click());
            if resp.clicked() {
                self.page.tab = t;
            }
            let sel = self.page.tab == t;
            let fill = if sel {
                ORANGE
            } else if resp.hovered() {
                TAB_HOVER
            } else {
                TAB_FILL
            };
            ui.painter().rect_filled(r, 0.0, fill);
            ui.painter()
                .rect_stroke(r, 0.0, Stroke::new(1.0, TAB_BORDER), StrokeKind::Inside);
            let colour = if sel {
                Color32::WHITE
            } else {
                Color32::from_gray(0xcc)
            };
            ui.painter()
                .text(r.center(), Align2::CENTER_CENTER, t, f.clone(), colour);
            x += w;
        }
    }

    /// A brush's General tab: the Brush Type group (or a curve's own row).
    fn general_tab(&mut self, ui: &mut egui::Ui, edits: &mut Vec<Edit>) {
        let Some(b) = self.page.brush.clone() else {
            return;
        };
        let locked = b.get("lock").is_some_and(Value::truthy);
        if self.page.curve {
            ui.horizontal(|ui| {
                let on = fio_geometry::patch::collides(&b);
                if check(ui, "Collision", on, true)
                    .on_hover_text(
                        "Whether the player, monsters, physics objects and shots collide with the curve: a rough mesh \
                         of its surface. Off: it is only seen.",
                    )
                    .clicked()
                {
                    // `_create_curve_group`: of every selected curve.
                    let curves = self.ed.selected_curves();
                    self.edit(Command::Curve(fio_editor::CurveCommand::Collision { curves, on: !on }));
                }
                ui.add_space(28.0);
                if check(ui, "Lock", locked, true).on_hover_text("Prevent selection/editing").clicked() {
                    edits.push(Edit::Prop("lock".into(), Value::Bool(!locked)));
                }
            });
            return;
        }
        group(ui, "Brush Type", |ui| {
            ui.horizontal(|ui| {
                ui.label("Shader:");
                let current = props::shader_of(&b);
                let mut idx = props::SHADERS
                    .iter()
                    .position(|s| *s == current)
                    .unwrap_or(0);
                let enabled = props::shader_enabled(&b);
                let (r, _) = ui.allocate_exact_size(vec2(130.0, 26.0), Sense::hover());
                let changed = ui
                    .add_enabled_ui(enabled, |ui| {
                        crate::qt::combo(
                            ui,
                            r,
                            ui.make_persistent_id("shader"),
                            &mut idx,
                            &props::SHADERS,
                        )
                    })
                    .inner;
                if changed {
                    match props::set_shader(&b, props::SHADERS[idx]) {
                        Ok(rec) => {
                            let to = (idx > 0).then_some("Shader");
                            edits.push(Edit::Record(
                                format!("Shader {}", props::SHADERS[idx]),
                                rec,
                                to,
                            ));
                        }
                        Err(e) => edits.push(Edit::Refused(e)),
                    }
                }
                ui.add_space(12.0);
                if check(ui, "Lock", locked, true)
                    .on_hover_text("Prevent selection/editing")
                    .clicked()
                {
                    edits.push(Edit::Prop("lock".into(), Value::Bool(!locked)));
                }
                // (What moves, and a physics body, have settings of their own.)
                let own = fio_physics::classify::is_mover_or_door(&b)
                    || b.get("is_physics").is_some_and(Value::truthy);
                if !own {
                    ui.add_space(12.0);
                    let only_seen = b.get("no_collision").is_some_and(Value::truthy);
                    if check(ui, "Collision", !only_seen, true)
                        .on_hover_text(
                            "Whether the player, monsters, physics objects and shots collide with the brush. Off: it \
                             is only seen (leaves, signs, trim).",
                        )
                        .clicked()
                    {
                        edits.push(Edit::Prop("no_collision".into(), Value::Bool(!only_seen)));
                    }
                }
            });
            section(ui, "Behaviours");
            egui::Grid::new("behaviours")
                .num_columns(2)
                .spacing(vec2(28.0, 6.0))
                .show(ui, |ui| {
                    for (i, (key, label, tip)) in props::BEHAVIOURS.iter().enumerate() {
                        let on = props::behaviour_on(&b, key);
                        let enabled = props::behaviour_enabled(&b, key);
                        let hit =
                            check(ui, label, on, enabled).on_hover_text(*tip).clicked() && enabled;
                        if hit && *key == "is_light_volume" {
                            self.page.to_light_volume = true;
                        } else if hit {
                            edits.push(self.behaviour(&b, key, !on));
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        });
    }

    /// A behaviour box ticked or unticked: the edit, or why not.
    fn behaviour(&self, b: &Map, key: &str, on: bool) -> Edit {
        use fio_app::brush_groups::{second_mover, MAX_MOVERS_MESSAGE};
        let moves = on && matches!(key, "is_mover" | "is_door");
        match props::set_behaviour(b, key, on) {
            Ok(_)
                if moves
                    && self
                        .page
                        .target
                        .is_some_and(|(o, _)| second_mover(&self.ed.world, o)) =>
            {
                Edit::Refused(MAX_MOVERS_MESSAGE.into())
            }
            Ok(mut rec) => {
                // A section is listed and wired by its name: it gets one.
                if on && key == "is_section" && !rec.get("name").is_some_and(Value::truthy) {
                    rec.insert("name", Value::Str(self.ed.free_section_name()));
                }
                let to = match (key, on) {
                    ("is_trigger", true) => Some("Trigger"),
                    ("is_mover", true) => Some("Mover"),
                    ("is_door", true) => Some("Door"),
                    ("is_physics", true) => Some("Physics"),
                    ("is_gravity_volume", true) => Some("Gravity"),
                    ("is_section", true) => Some("Section"),
                    _ => None,
                };
                Edit::Record(format!("Set {key}"), rec, to)
            }
            Err(e) => Edit::Refused(e),
        }
    }

    /// A LogicState's values in Play (`_runtime_data`).
    fn live_state(&mut self, o: ObjectRef) -> Option<fio_logic::values::StateMap> {
        let ObjectRef::Thing(h) = o else { return None };
        let state = |app: &App| {
            app.ed.world.things.row(h).is_some_and(|r| {
                props::class_of(&app.ed.world.things.kind[r]) == props::Class::LogicState
            })
        };
        if !self.playing() || !state(self) {
            return None;
        }
        self.sim_home();
        self.session.as_ref()?.logic_state(o).cloned()
    }

    /// Send the page's edits as editor commands: one per object reached
    /// (the primary, and the rest of the selection that has the key).
    fn apply_edits(&mut self, o: ObjectRef, edits: Vec<Edit>) {
        for e in edits {
            match e {
                Edit::Prop(key, value) => {
                    let mut targets = vec![o];
                    targets.extend(props::shared_targets(
                        &self.ed.world,
                        &self.ed.selection,
                        o,
                        &key,
                    ));
                    // The LogicStates of one store name are persistent all or none.
                    if key == "persistent" {
                        for t in targets.clone() {
                            let ObjectRef::Thing(h) = t else { continue };
                            for (twin, _) in props::same_store(&self.ed.world, h) {
                                if !targets.contains(&ObjectRef::Thing(twin)) {
                                    targets.push(ObjectRef::Thing(twin));
                                }
                            }
                        }
                    }
                    let mut cmds = Vec::new();
                    let fill = self.big_world_terrain(o, &key, &value);
                    for &t in &targets {
                        let unchanged =
                            match t {
                                ObjectRef::Brush(h) => self.ed.world.brushes.row(h).map(|r| {
                                    self.ed.world.brushes.records[r].get(&key) == Some(&value)
                                }),
                                ObjectRef::Thing(h) => self.ed.world.things.row(h).map(|r| {
                                    self.ed.world.things.props[r].get(&key) == Some(&value)
                                }),
                            };
                        if unchanged != Some(false) {
                            continue;
                        }
                        cmds.extend(self.portal_turn(t, &key, &value));
                        let (key, value) = (key.clone(), value.clone());
                        cmds.push(match t {
                            ObjectRef::Brush(brush) => Command::SetBrushField { brush, key, value },
                            ObjectRef::Thing(thing) => {
                                Command::SetThingProperty { thing, key, value }
                            }
                        });
                    }
                    if key == "water_high_quality" {
                        let waters: Vec<_> = cmds
                            .iter()
                            .filter_map(|c| match c {
                                Command::SetBrushField { brush, .. } => {
                                    Some(ObjectRef::Brush(*brush))
                                }
                                _ => None,
                            })
                            .collect();
                        cmds.extend(
                            waters
                                .into_iter()
                                .filter_map(|w| self.goes_with(w, &key, &value)),
                        );
                    }
                    cmds.extend(self.portal_sync(o, &key, &value));
                    if key == "store_name" && !cmds.is_empty() {
                        cmds.extend(props::joins_store(&self.ed.world, &targets, &value));
                    }
                    let edited = !cmds.is_empty();
                    let (made, open) = fill;
                    cmds.extend(made.filter(|_| edited));
                    // One step, as Python's one save_state for the panel edit.
                    match cmds.len() {
                        0 => {}
                        1 => self.cmds.push(cmds.pop().unwrap()),
                        _ => self.cmds.push(Command::Together {
                            label: format!("Set {key}"),
                            commands: cmds,
                        }),
                    }
                    if edited && open {
                        self.open_terrain_editor();
                    }
                }
                Edit::Keys {
                    label,
                    record,
                    keys,
                    colour,
                } => {
                    let ObjectRef::Brush(brush) = o else { continue };
                    let w = &self.ed.world;
                    // The other selected brushes, each as the edit leaves it.
                    let mut others: Vec<(fio_world::Handle, Map)> = Vec::new();
                    for (k, v) in &keys {
                        for t in props::shared_targets(w, &self.ed.selection, o, k) {
                            let ObjectRef::Brush(h) = t else { continue };
                            let i = others.iter().position(|(b, _)| *b == h).unwrap_or_else(|| {
                                others.push((h, w.brushes.record(h).cloned().unwrap_or_default()));
                                others.len() - 1
                            });
                            others[i].1.insert(k.as_str(), v.clone());
                        }
                    }
                    if let Some(c) = &colour {
                        let brushes = self.ed.selection.iter().filter_map(|t| {
                            if let ObjectRef::Brush(h) = t {
                                Some(*h)
                            } else {
                                None
                            }
                        });
                        others.extend(brushes.filter(|h| *h != brush).filter_map(|h| {
                            Some((h, fio_app::forms::recoloured(w.brushes.record(h)?, c)?))
                        }));
                    }
                    others.retain(|(h, r)| w.brushes.record(*h) != Some(r));
                    let mut cmds = vec![Command::SetBrushRecord {
                        brush,
                        label: label.clone(),
                        record,
                    }];
                    cmds.extend(others.into_iter().map(|(brush, record)| {
                        Command::SetBrushRecord {
                            brush,
                            label: label.clone(),
                            record,
                        }
                    }));
                    match cmds.len() {
                        1 => self.cmds.push(cmds.pop().unwrap()),
                        _ => self.cmds.push(Command::Together {
                            label,
                            commands: cmds,
                        }),
                    }
                }
                Edit::Component(key, i, value) => {
                    let mut cmds = Vec::new();
                    let w = &self.ed.world;
                    let own = |t: ObjectRef| match t {
                        ObjectRef::Brush(h) => w
                            .brushes
                            .row(h)
                            .and_then(|r| w.brushes.records[r].get(&key).cloned()),
                        ObjectRef::Thing(h) => w
                            .things
                            .row(h)
                            .and_then(|r| w.things.props[r].get(&key).cloned()),
                    };
                    let mut targets = vec![(o, value.clone())];
                    let element = value.as_array().and_then(|a| a.get(i)).cloned();
                    for t in props::shared_targets(w, &self.ed.selection, o, &key) {
                        // Their own list, with just that element.
                        if let (Some(Value::Array(mut a)), Some(e)) = (own(t), element.clone()) {
                            if i < a.len() {
                                a[i] = e;
                                targets.push((t, Value::Array(a)));
                            }
                        }
                    }
                    for (t, v) in targets {
                        if own(t).as_ref() == Some(&v) {
                            continue;
                        }
                        let key = key.clone();
                        cmds.push(match t {
                            ObjectRef::Brush(brush) => Command::SetBrushField {
                                brush,
                                key,
                                value: v,
                            },
                            ObjectRef::Thing(thing) => Command::SetThingProperty {
                                thing,
                                key,
                                value: v,
                            },
                        });
                    }
                    match cmds.len() {
                        0 => {}
                        1 => self.cmds.push(cmds.pop().unwrap()),
                        _ => self.cmds.push(Command::Together {
                            label: format!("Set {key}"),
                            commands: cmds,
                        }),
                    }
                }
                Edit::Record(label, record, to) => match o {
                    ObjectRef::Brush(brush) => {
                        self.cmds.push(Command::SetBrushRecord {
                            brush,
                            label,
                            record,
                        });
                        self.page.next_tab = to;
                    }
                    ObjectRef::Thing(thing) => self.cmds.push(Command::SetThingProps {
                        thing,
                        label,
                        props: record,
                    }),
                },
                Edit::Shared {
                    record,
                    changed,
                    removed,
                    keys,
                    component,
                    collection,
                } => {
                    let ObjectRef::Thing(thing) = o else { continue };
                    let label = format!(
                        "Set {}",
                        changed.first().map(String::as_str).unwrap_or("properties")
                    );
                    let mut cmds = Vec::new();
                    match (changed.as_slice(), removed) {
                        ([key], false) => {
                            let value = record.get(key).cloned().unwrap_or(Value::Null);
                            cmds.push(Command::SetThingProperty {
                                thing,
                                key: key.clone(),
                                value,
                            });
                        }
                        _ => cmds.push(Command::SetThingProps {
                            thing,
                            label: label.clone(),
                            props: record,
                        }),
                    }
                    // The rest of the selection, each by its own rules.
                    let w = &self.ed.world;
                    if self.ed.selection.len() >= 2 {
                        for &t in &self.ed.selection {
                            let ObjectRef::Thing(h) = t else { continue };
                            let Some(r) = w.things.row(h).filter(|_| t != o) else {
                                continue;
                            };
                            let before = &w.things.props[r];
                            let mut after = before.clone();
                            for (k, v) in &keys {
                                let i = component.as_ref().filter(|(c, _)| c == k).map(|(_, i)| *i);
                                fio_app::forms::share(&mut after, k, v, i, collection);
                            }
                            for (k, v) in after
                                .iter()
                                .filter(|(k, v)| before.get(k.as_str()) != Some(*v))
                            {
                                cmds.push(Command::SetThingProperty {
                                    thing: h,
                                    key: k.to_string(),
                                    value: v.clone(),
                                });
                            }
                        }
                    }
                    match cmds.len() {
                        1 => self.cmds.push(cmds.pop().unwrap()),
                        _ => self.cmds.push(Command::Together {
                            label,
                            commands: cmds,
                        }),
                    }
                }
                Edit::Refused(why) => {
                    self.ui.status = why.clone();
                    self.log("Error", why);
                }
            }
        }
    }
}

impl App {
    /// A portal's Angle turns it: its drawing, its mark and Play read
    /// `rotation` first (`update_object_prop`, `_set_prop`).
    fn portal_turn(&self, o: ObjectRef, key: &str, value: &Value) -> Option<Command> {
        let ObjectRef::Thing(thing) = o else {
            return None;
        };
        let w = &self.ed.world;
        let row = w.things.row(thing).filter(|_| key == "angle")?;
        if props::class_of(&w.things.kind[row]) != props::Class::Portal {
            return None;
        }
        let mut turn = w.things.props[row].get("rotation")?.as_array()?.clone();
        *turn.first_mut()? = Value::Float(value.as_f64()?);
        Some(Command::SetThingProperty {
            thing,
            key: "rotation".into(),
            value: Value::Array(turn),
        })
    }

    /// Big World's "Fill world with terrain" on a map with none makes one,
    /// and switching it (or Infinite) on opens the Terrain Editor
    /// (`sync_bigworld_terrain`): the terrain to add, and whether to open.
    fn big_world_terrain(&self, o: ObjectRef, key: &str, value: &Value) -> (Option<Command>, bool) {
        use fio_sim::terrain::edit;
        const NO: (Option<Command>, bool) = (None, false);
        let ObjectRef::Thing(h) = o else { return NO };
        let w = &self.ed.world;
        let Some(row) = w.things.row(h) else {
            return NO;
        };
        let ours = matches!(
            props::token(&w.things.kind[row]).as_str(),
            "bigworld" | "bigworldsettings"
        );
        if !ours
            || self.playing()
            || !matches!(
                key,
                "terrain_fill" | "terrain_infinite" | "enabled" | "terrain_stream_radius"
            )
        {
            return NO;
        }
        let p = &w.things.props[row];
        let on = |k: &str, default| {
            if k == key {
                value.truthy()
            } else {
                fio_app::forms::flag(p, k, default)
            }
        };
        let there = !fio_sim::terrain::records(w).is_empty();
        let made = (!there && on("enabled", true) && on("terrain_fill", false))
            .then(|| edit::added(w, edit::new_terrain(&crate::terrain_edit_ui::new_id())).ok())
            .flatten()
            .map(|list| Command::SetLevel {
                label: "Add Terrain".into(),
                values: edit::level_values(list),
                run: 0,
            });
        let open = matches!(key, "terrain_fill" | "terrain_infinite")
            && value.truthy()
            && (there || made.is_some());
        (made, open)
    }

    /// Linked portals share one active state (`editor.portal_links`): a
    /// portal's new link (`sync_group_to`) or its Active
    /// (`set_group_active`) brings the rest of its group along.
    fn portal_sync(&self, o: ObjectRef, key: &str, value: &Value) -> Vec<Command> {
        let ObjectRef::Thing(h) = o else {
            return Vec::new();
        };
        let w = &self.ed.world;
        let Some(row) = w.things.row(h) else {
            return Vec::new();
        };
        if props::class_of(&w.things.kind[row]) != props::Class::Portal
            || !matches!(key, "portal_target" | "active")
        {
            return Vec::new();
        }
        let p = &w.things.props[row];
        let target = if key == "portal_target" {
            py_str(value)
        } else {
            fio_app::forms::text_of(p, "portal_target", "")
        };
        let active = if key == "active" {
            value.truthy()
        } else {
            fio_app::forms::flag(p, "active", true)
        };
        fio_app::forms::portal_group_with(w, row, &target)
            .into_iter()
            .filter(|&r| {
                r != row && fio_app::forms::flag(&w.things.props[r], "active", true) != active
            })
            .map(|r| Command::SetThingProperty {
                thing: w.things.handle(r),
                key: "active".into(),
                value: Value::Bool(active),
            })
            .collect()
    }
}

/// A brush's edit that is not one key, set the same on all: several keys at
/// once, one of its colour, or one written on this brush alone (`own`).
fn brush_keys(base: &Map, w: &Map, own: &[&str]) -> Option<Edit> {
    let keys = fio_app::forms::brush_shared_keys(base, w, own);
    let label = match changes(base, w) {
        Edit::Prop(..) if !keys.is_empty() => return None,
        Edit::Prop(key, _) => format!("Set {key}"),
        Edit::Record(label, ..) => label,
        _ => return None,
    };
    let colour = w
        .get("colour")
        .filter(|c| {
            !own.contains(&"colour")
                && (base.get("colour") != Some(*c)
                    || base.contains_key("tint") && !w.contains_key("tint"))
        })
        .cloned();
    Some(Edit::Keys {
        label,
        record: w.clone(),
        keys,
        colour,
    })
}

/// What a brush's working copy changed: one key set is a property edit
/// (shared with the rest of the selection, as `update_object_prop`); more,
/// or a key taken off, the whole record.
fn changes(base: &Map, w: &Map) -> Edit {
    let set: Vec<&str> = w
        .iter()
        .filter(|(k, v)| base.get(k.as_str()) != Some(*v))
        .map(|(k, _)| k.as_str())
        .collect();
    let removed = base.iter().any(|(k, _)| !w.contains_key(k.as_str()));
    match set.as_slice() {
        [key] if !removed => {
            Edit::Prop(key.to_string(), w.get(key).cloned().unwrap_or(Value::Null))
        }
        _ => Edit::Record(
            format!("Edit {}", set.first().copied().unwrap_or("properties")),
            w.clone(),
            None,
        ),
    }
}

/// Python's `IO_REGISTRY` built once.
pub(crate) fn io_registry() -> &'static fio_logic::registry::IoRegistry {
    static REG: std::sync::OnceLock<fio_logic::registry::IoRegistry> = std::sync::OnceLock::new();
    REG.get_or_init(fio_logic::registry::IoRegistry::with_defaults)
}

/// "name (label), ..." as the green label shows it.
fn targeted_text(sources: Vec<(String, String)>) -> String {
    sources
        .iter()
        .map(|(n, t)| format!("{n} ({t})"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Python's `_Style.CHECKBOX`: a 22 px square, orange when ticked; greyed
/// out when the brush's kind excludes it.
/// The label column's least width: a page's forms are drawn as several
/// grids (a group, a dedicated widget between rows), and Python's one
/// `QFormLayout` lines their fields up.
pub(crate) const LABEL_W: f32 = 132.0;

pub(crate) fn check(ui: &mut egui::Ui, label: &str, on: bool, enabled: bool) -> egui::Response {
    let f = crate::qt::font(ui);
    let tw = crate::qt::text_width(ui, label, &f);
    let (r, resp) = ui.allocate_exact_size(
        vec2(22.0 + 6.0 + tw, 24.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let bx = Rect::from_min_size(pos2(r.min.x, r.center().y - 11.0), vec2(22.0, 22.0));
    let (fill, border, text) = if !enabled {
        (
            BOX_DISABLED,
            Color32::from_rgb(0x3a, 0x3a, 0x3a),
            TEXT_DISABLED,
        )
    } else {
        (
            if on { ORANGE } else { BOX_OFF },
            TAB_BORDER,
            Color32::from_gray(0xdd),
        )
    };
    let p = ui.painter();
    p.rect_filled(bx, 0.0, fill);
    p.rect_stroke(bx, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    if on {
        let c = bx.center();
        let pts = [
            c + vec2(-6.0, 0.0),
            c + vec2(-2.0, 5.0),
            c + vec2(7.0, -6.0),
        ];
        p.line_segment(
            [pts[0], pts[1]],
            Stroke::new(
                2.5,
                if enabled {
                    Color32::WHITE
                } else {
                    TEXT_DISABLED
                },
            ),
        );
        p.line_segment(
            [pts[1], pts[2]],
            Stroke::new(
                2.5,
                if enabled {
                    Color32::WHITE
                } else {
                    TEXT_DISABLED
                },
            ),
        );
    }
    p.text(
        pos2(bx.max.x + 6.0, r.center().y),
        Align2::LEFT_CENTER,
        label,
        f,
        text,
    );
    resp
}

/// `_Style.group_box('#F08000')`: an orange frame, its title on the line.
pub(crate) fn group(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    group_in(ui, title, ORANGE, body)
}

/// `_Style.group_box(colour)`.
pub(crate) fn group_in(
    ui: &mut egui::Ui,
    title: &str,
    colour: Color32,
    body: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(12.0);
    let out = egui::Frame::NONE
        .stroke(Stroke::new(1.0, colour))
        .inner_margin(egui::Margin {
            left: 9,
            right: 9,
            top: 14,
            bottom: 9,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui)
        });
    let r = out.response.rect;
    let f = crate::qt::bold(ui);
    let tw = crate::qt::text_width(ui, title, &f);
    if title.is_empty() {
        return;
    }
    let t = Rect::from_min_size(pos2(r.min.x + 8.0, r.min.y - 8.0), vec2(tw + 8.0, 16.0));
    ui.painter().rect_filled(t, 0.0, GROUP_TITLE_FILL);
    ui.painter()
        .text(t.center(), Align2::CENTER_CENTER, title, f, colour);
}

/// A collapsible section's header: a triangle (right closed, down open)
/// and the title, in orange.
pub(crate) fn disclosure(ui: &mut egui::Ui, title: &str, open: bool) -> egui::Response {
    let f = crate::qt::bold(ui);
    let tw = crate::qt::text_width(ui, title, &f);
    let (r, resp) = ui.allocate_exact_size(vec2(16.0 + tw, 22.0), Sense::click());
    let c = pos2(r.min.x + 6.0, r.center().y);
    let pts = if open {
        vec![
            c + vec2(-5.0, -3.0),
            c + vec2(5.0, -3.0),
            c + vec2(0.0, 4.0),
        ]
    } else {
        vec![
            c + vec2(-3.0, -5.0),
            c + vec2(4.0, 0.0),
            c + vec2(-3.0, 5.0),
        ]
    };
    ui.painter()
        .add(egui::Shape::convex_polygon(pts, ORANGE, Stroke::NONE));
    ui.painter().text(
        pos2(r.min.x + 16.0, r.center().y),
        Align2::LEFT_CENTER,
        title,
        f,
        ORANGE,
    );
    resp
}

/// `_Style.SECTION`: an orange bold heading over an orange rule.
pub(crate) fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    let r = ui.add(egui::Label::new(
        egui::RichText::new(text).strong().color(ORANGE),
    ));
    let y = r.rect.max.y + 3.0;
    ui.painter().line_segment(
        [pos2(r.rect.min.x, y), pos2(ui.max_rect().max.x, y)],
        Stroke::new(1.0, ORANGE),
    );
    ui.add_space(6.0);
}

/// A `QFormLayout` of rows: label, control. Edits are pushed as they end
/// (a text field on losing focus; a number when its drag ends or it is typed).
fn form(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    rows: &mut [Row],
    edits: &mut Vec<Edit>,
) {
    egui::Grid::new(salt)
        .num_columns(2)
        .spacing(vec2(8.0, 4.0))
        .min_col_width(LABEL_W)
        .show(ui, |ui| {
            for row in rows.iter_mut() {
                match row {
                    Row::Angle { key, index } => {
                        ui.label("Angle:");
                        let (r, _) = ui.allocate_exact_size(vec2(110.0, 26.0), Sense::hover());
                        if crate::qt::combo(
                            ui,
                            r,
                            ui.make_persistent_id(("angle", key.as_str())),
                            index,
                            &props::ANGLES,
                        ) {
                            edits.push(Edit::Prop(key.clone(), Value::Float(*index as f64 * 45.0)));
                        }
                    }
                    Row::Check { key, label, on } => {
                        ui.label("");
                        if check(ui, label, *on, true).clicked() {
                            *on = !*on;
                            edits.push(Edit::Prop(key.clone(), Value::Bool(*on)));
                        }
                    }
                    Row::Int {
                        key,
                        label,
                        value,
                        min,
                        max,
                        step,
                    } => {
                        ui.label(format!("{label}:"));
                        let r = ui.add(
                            egui::DragValue::new(value)
                                .range(*min..=*max)
                                .speed(*step as f64 * 0.25),
                        );
                        if r.drag_stopped() || (r.changed() && !r.dragged()) {
                            edits.push(Edit::Prop(key.clone(), Value::Int(*value)));
                        }
                    }
                    Row::Float {
                        key,
                        label,
                        value,
                        min,
                        max,
                        step,
                        decimals,
                    } => {
                        ui.label(format!("{label}:"));
                        let r = ui.add(
                            egui::DragValue::new(value)
                                .range(*min..=*max)
                                .speed(*step * 0.25)
                                .fixed_decimals(*decimals),
                        );
                        if r.drag_stopped() || (r.changed() && !r.dragged()) {
                            edits.push(Edit::Prop(key.clone(), Value::Float(*value)));
                        }
                    }
                    Row::Text { key, label, text } => {
                        ui.label(format!("{label}:"));
                        let r = ui.add(
                            egui::TextEdit::singleline(text)
                                .desired_width(ui.available_width().max(120.0)),
                        );
                        if r.lost_focus() {
                            // As typed; a list keeps its shape (the panel's
                            // caller compares it before sending).
                            let v = match fio_json::parse_bytes(text.as_bytes()) {
                                Ok(v @ (Value::Array(_) | Value::Object(_))) => v,
                                _ => Value::Str(text.clone()),
                            };
                            edits.push(Edit::Prop(key.clone(), v));
                        }
                    }
                }
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console_tests::{app, app_with, level, props, thing, undo};
    use fio_app::forms;

    /// Draw the page of the selection, its first object's.
    fn draw(a: &mut App) {
        let ctx = egui::Context::default();
        ctx.run_ui(Default::default(), |ui| a.property_page(ui))
            .textures_delta
            .clear();
        a.sim_home();
    }

    /// Select `names` (the first is the page's), and edit the page.
    fn edit_page(
        a: &mut App,
        names: &[&str],
        f: impl FnOnce(&mut Map, &mut crate::forms_ui::FormState),
    ) {
        let all = names.iter().map(|n| thing(a, n)).collect();
        a.edit_now(Command::Select(all));
        draw(a);
        assert_eq!(
            a.page.target.map(|t| t.0),
            Some(thing(a, names[0])),
            "the page's object"
        );
        f(a.page.brush.as_mut().unwrap(), &mut a.page.form);
        draw(a);
    }

    fn put(b: &mut Map, key: &str, v: Value) {
        forms::set(b, key, v).unwrap();
    }

    /// A page as the window has it, drawn with no window: `FIO_PAGE_PICTURE`
    /// names the PNG, `FIO_PAGE_OF` the kind of thing and the tab (`monster
    /// AI`). Without a graphics card, or with nothing asked for, it only lays
    /// the page out.
    #[test]
    fn a_page_can_be_drawn_with_no_window() {
        let asked = std::env::var("FIO_PAGE_OF").unwrap_or("monster AI".into());
        let (kind, tab) = asked.split_once(' ').unwrap();
        let thing_of = format!(
            r#",{{"type":"{kind}","pos":[0,96,0],"properties":{{"type":"{kind}","name":"Guard","id":"guard"}}}}"#
        );
        let mut a = app_with("page-picture", &thing_of);
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
        crate::qt::apply_style(&ctx);
        a.egui_ctx = ctx.clone();
        let it = thing(&a, "Guard");
        a.edit_now(Command::Select(vec![it]));
        let size = vec2(420.0, 900.0);
        let mut textures = egui::TexturesDelta::default();
        let mut shapes = Vec::new();
        for frame in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                time: Some(f64::from(frame)),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| {
                egui::Frame::central_panel(ui.style()).show(ui, |ui| a.property_page(ui));
            });
            a.sim_home();
            a.page.next_tab = a.page.tabs.iter().copied().find(|t| *t == tab);
            a.page.tab = a.page.next_tab.unwrap_or(a.page.tab);
            textures.append(out.textures_delta);
            shapes = out.shapes;
        }
        assert_eq!(a.page.tab, tab);
        let Some(to) = std::env::var_os("FIO_PAGE_PICTURE") else {
            return textures.clear();
        };
        let picture = drawn(&ctx.tessellate(shapes, 1.0), textures, [420, 900]);
        crate::no_window::write(&picture, std::path::Path::new(&to)).unwrap();
    }

    /// What egui drew, on a card of its own.
    fn drawn(
        prims: &[egui::ClippedPrimitive],
        mut textures: egui::TexturesDelta,
        size: [u32; 2],
    ) -> crate::gfx::Capture {
        use fio_app::drawn::{draw_ui, Begin as _};
        let card = crate::gfx::Card::open(crate::gfx::instance(), None).expect("a graphics card");
        let (device, queue) = (&card.device, &card.queue);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut egui = egui_wgpu::Renderer::new(device, format, Default::default());
        for (id, deltas) in &textures.set {
            for delta in deltas.iter() {
                egui.update_texture(device, queue, *id, delta);
            }
        }
        textures.clear();
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: 1.0,
        };
        let mut enc = device.create_command_encoder(&Default::default());
        let user = egui.update_buffers(device, queue, &mut enc, prims, &screen);
        {
            let pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            draw_ui(&egui, &mut pass.forget_lifetime(), prims, &screen, true);
        }
        let row = (size[0] * 4).div_ceil(256) * 256;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * size[1]),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(size[1]),
                },
            },
            extent,
        );
        queue.submit(user.into_iter().chain([enc.finish()]));
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range().unwrap();
        let rows = data.chunks_exact(row as usize);
        crate::gfx::Capture {
            width: size[0],
            height: size[1],
            rgba: rows
                .flat_map(|r| r[..size[0] as usize * 4].to_vec())
                .collect(),
        }
    }

    #[test]
    fn a_portals_angle_turns_it_in_one_step() {
        let mut a = app("portal-angle");
        a.edit_now(Command::Select(vec![thing(&a, "A"), thing(&a, "B")]));
        draw(&mut a);
        let before = level(&a);
        a.apply_edits(
            thing(&a, "A"),
            vec![Edit::Prop("angle".into(), Value::Float(90.0))],
        );
        a.sim_home();
        for name in ["A", "B"] {
            let turn = props(&a, name)
                .get("rotation")
                .and_then(Value::as_array)
                .unwrap();
            assert_eq!(turn[0], Value::Float(90.0), "{name}");
        }
        undo(&mut a);
        assert_eq!(level(&a), before);
    }

    #[test]
    fn a_colour_goes_to_every_selected_brush_that_takes_one() {
        let mut a = app("colours");
        for (name, key, v) in [
            ("wall", "tint", forms::floats([1.0, 0.0, 0.0])),
            ("wall", "colour", forms::floats([0.5; 3])),
        ] {
            let ObjectRef::Brush(brush) = thing(&a, name) else {
                panic!()
            };
            a.edit_now(Command::SetBrushField {
                brush,
                key: key.into(),
                value: v,
            });
        }
        let red = forms::floats([1.0, 0.0, 0.0]);
        assert!(props(&a, "door1").get("colour").is_none());
        a.edit_now(Command::Select(vec![
            thing(&a, "wall"),
            thing(&a, "door1"),
            thing(&a, "pad"),
        ]));
        draw(&mut a);
        let before = level(&a);
        edit_page(&mut a, &["wall", "door1", "pad"], |b, _| {
            put(b, "colour", red.clone())
        });
        for name in ["wall", "door1"] {
            assert_eq!(
                (props(&a, name).get("colour"), props(&a, name).get("tint")),
                (Some(&red), None),
                "{name}"
            );
        }
        assert!(
            props(&a, "pad").get("colour") != Some(&red),
            "a trigger takes none"
        );
        undo(&mut a);
        assert_eq!(level(&a), before);
        // Reset: this brush alone.
        edit_page(&mut a, &["wall", "door1"], |b, st| {
            put(b, "colour", forms::floats([0.8; 3]));
            st.own.push("colour");
        });
        assert!(props(&a, "door1").get("colour").is_none());
        assert_eq!(
            props(&a, "wall").get("colour"),
            Some(&forms::floats([0.8; 3]))
        );
    }

    #[test]
    fn a_brush_edit_of_several_keys_is_shared_key_by_key() {
        let mut a = app("rotate");
        for (name, dir) in [("wall", true), ("door1", true), ("pad", false)] {
            let ObjectRef::Brush(brush) = thing(&a, name) else {
                panic!()
            };
            a.edit_now(Command::SetBrushField {
                brush,
                key: "rotate".into(),
                value: Value::Bool(false),
            });
            if dir {
                a.edit_now(Command::SetBrushField {
                    brush,
                    key: "direction".into(),
                    value: forms::floats([0.0, 1.0, 0.0]),
                });
            }
        }
        let before = level(&a);
        edit_page(&mut a, &["wall", "door1", "pad"], |b, _| {
            put(b, "rotate", Value::Bool(true))
        });
        for name in ["wall", "door1", "pad"] {
            let p = props(&a, name);
            assert_eq!(p.get("rotate"), Some(&Value::Bool(true)));
            assert_eq!(
                p.get("direction"),
                (name != "pad").then(|| forms::floats([0.0; 3])).as_ref(),
                "{name}"
            );
        }
        undo(&mut a);
        assert_eq!(level(&a), before);
        // Needs a key: this door alone.
        for name in ["wall", "door1"] {
            let ObjectRef::Brush(brush) = thing(&a, name) else {
                panic!()
            };
            a.edit_now(Command::SetBrushField {
                brush,
                key: "door_needs_key".into(),
                value: Value::Bool(false),
            });
        }
        edit_page(&mut a, &["door1", "wall"], |b, _| {
            put(b, "door_needs_key", Value::Bool(true))
        });
        assert_eq!(
            props(&a, "door1").get("door_needs_key"),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            props(&a, "wall").get("door_needs_key"),
            Some(&Value::Bool(false))
        );
    }

    #[test]
    fn a_group_takes_no_second_mover() {
        let mut a = app("second-mover");
        let wall = thing(&a, "wall");
        let tick = |a: &mut App, key: &str| {
            a.edit_now(Command::Select(vec![wall]));
            draw(a);
            let b = props(a, "wall").clone();
            matches!(a.behaviour(&b, key, true), Edit::Refused(why) if why == fio_app::brush_groups::MAX_MOVERS_MESSAGE)
        };
        assert!(!tick(&mut a, "is_mover"));
        for name in ["wall", "door1"] {
            let ObjectRef::Brush(brush) = thing(&a, name) else {
                panic!()
            };
            a.edit_now(Command::SetBrushField {
                brush,
                key: "brush_group".into(),
                value: Value::Str("g".into()),
            });
        }
        assert!(tick(&mut a, "is_mover") && tick(&mut a, "is_door") && !tick(&mut a, "is_trigger"));
    }

    #[test]
    fn filling_the_world_makes_a_terrain_and_opens_its_editor() {
        let mut a = app_with(
            "world-fill",
            r#", {"type": "bigworld", "pos": [0, 0, 0], "properties": {"name": "big", "id": "t-big"}}"#,
        );
        edit_page(&mut a, &["big"], |_, _| ());
        let before = level(&a);
        assert!(fio_sim::terrain::records(&a.ed.world).is_empty());
        edit_page(&mut a, &["big"], |p, _| {
            p.insert("terrain_fill", Value::Bool(true));
        });
        assert_eq!(fio_sim::terrain::records(&a.ed.world).len(), 1);
        assert!(a.ui.terrain.open);
        undo(&mut a);
        assert_eq!(level(&a), before, "one step");
        // Switched off, or a radius: nothing opens.
        a.ui.terrain.open = false;
        edit_page(&mut a, &["big"], |p, _| {
            p.insert("terrain_stream_radius", Value::Float(512.0));
        });
        assert!(!a.ui.terrain.open && fio_sim::terrain::records(&a.ed.world).is_empty());
    }

    /// The box goes for every LogicState of the store's name, in one step.
    #[test]
    fn logic_states_of_one_store_are_persistent_together() {
        let state = |name: &str, store: &str| {
            format!(
                r#", {{"type": "logicstate", "pos": [0, 0, 0], "properties": {{"name": "{name}", "id": "t-{name}", "store_name": "{store}"}}}}"#
            )
        };
        let all = [
            state("one", "s"),
            state("two", "s"),
            state("late", "other"),
            state("bare", ""),
            state("empty", ""),
        ];
        let mut a = app_with("persistent", &all.concat());
        let on = |a: &App| {
            ["one", "two", "late", "bare", "empty"]
                .map(|n| props(a, n).get("persistent").is_some_and(Value::truthy))
        };
        let tick = |a: &mut App, name: &str, to: bool| {
            edit_page(a, &[name], |_, form| form.persist = Some(to))
        };
        edit_page(&mut a, &["late"], |_, _| ());
        edit_page(&mut a, &["one"], |_, _| ());
        let before = level(&a);
        tick(&mut a, "one", true);
        assert_eq!(on(&a), [true, true, false, false, false]);
        undo(&mut a);
        assert_eq!(level(&a), before, "one step");
        tick(&mut a, "two", true);
        // Whoever takes the name is too.
        edit_page(&mut a, &["late"], |b, _| {
            forms::set_thing(b, "store_name", Value::Str("s".into()))
        });
        assert_eq!(on(&a), [true, true, true, false, false]);
        tick(&mut a, "late", false);
        assert_eq!(on(&a), [false; 5]);
        // Those of no name are each alone.
        tick(&mut a, "bare", true);
        assert_eq!(on(&a), [false, false, false, true, false]);
        // One that says no while another of its store says yes (of a map made
        // elsewhere): its box is ticked, and a click there goes for both.
        let two = thing(&a, "two");
        let ObjectRef::Thing(h) = two else { panic!() };
        a.edit_now(Command::SetThingProperty {
            thing: h,
            key: "persistent".into(),
            value: Value::Bool(true),
        });
        assert_eq!(on(&a)[..3], [false, true, false]);
        edit_page(&mut a, &["one"], |_, form| {
            assert!(form.persistent, "ticked");
            form.persist = Some(false);
        });
        assert_eq!(on(&a)[..3], [false; 3]);
    }

    #[test]
    fn a_logic_state_shows_plays_values() {
        let mut a = app_with(
            "live-state",
            r#", {"type": "logicstate", "pos": [0, 0, 0], "properties": {"name": "st", "id": "t-st", "initial_data": {"n": 1}}}"#,
        );
        edit_page(&mut a, &["st"], |_, _| ());
        assert!(a.page.form.live.is_none(), "not in Play");
        a.toggle_play();
        let st = thing(&a, "st");
        let set = |a: &mut App| {
            crate::console_tests::run(a, "send st SetValue n=7");
            for _ in 0..5 {
                a.sim_home();
                let s = a.session.as_mut().unwrap();
                s.step(&mut a.ed.world, &Default::default());
            }
        };
        set(&mut a);
        a.page.form.refresh = true;
        draw(&mut a);
        let live = a.live_state(st).expect("in Play");
        assert_eq!(a.page.form.live.as_ref(), Some(&live));
        let rows = forms::state_rows(props(&a, "st"), a.page.form.live.as_ref());
        assert_eq!(
            (rows[0].value.as_str(), rows[0].state),
            ("7", forms::StateOf::Changed)
        );
    }
}
