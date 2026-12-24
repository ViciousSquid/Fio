//! The property editor's I/O tab (`editor/io_editor_widget.py`):
//! `IOEditorWidget` (the Output Connections table and its Add / Edit /
//! Remove / Copy), `IOConnectionDialog` (one connection) and
//! `IOInputsWidget` (the inputs this object takes), with the I/O Enabled
//! box an entity's tab has above them (`PropertyEditor.
//! _create_io_tab_for_thing`; a brush's tab, `_create_io_tab_for_brush`,
//! has none).
//!
//! A connection is stored identity-first: its `target_id` is the target's
//! UUID, and `target` the name it had, kept for display and for maps from
//! before ids. The table shows a target by its UUID first, so a renamed
//! target shows its current name (`_resolve_connection_target`), and the
//! dialog stores the UUID of whatever its Target field resolves to
//! (`_resolve_target`).
//!
//! What the tab shows is worked out when the page is built
//! ([`IoTab::build`]), never per frame: the rows with their colours and
//! tooltips, the outputs and the inputs. The dialog works out its lists
//! when it opens, and the Target Input choices again only when the Target
//! field's text changes. Every edit is one `Command::EditConnections`, so
//! it is one undo step.

use crate::qt::ShowDialog;
use egui::{pos2, vec2, Align2, Color32, FontId, Id, Rect, Sense, Stroke, StrokeKind};
use fio_editor::Command;
use fio_json::{Map, Value};
use fio_logic::connection::OutputConnection;
use fio_logic::groups::GroupScene;
#[cfg(test)]
use fio_logic::index::{validate_all_scene_connections, SceneEntity, PROBLEM_MISSING_TARGET};
use fio_logic::index::{
    validate_connection, ResolvedTarget, PROBLEM_UNKNOWN_INPUT, PROBLEM_UNKNOWN_OUTPUT,
};
use fio_logic::manager::{entity_type_for_io, EntityKind, EntityRef};
use fio_logic::pystr::{py_str, py_strip};
use fio_logic::registry::IoRegistry;
use fio_world::{ObjectRef, World};

const HEADER_OUT: Color32 = Color32::from_rgb(0x2D, 0x5A, 0x6B);
const HEADER_IN: Color32 = Color32::from_rgb(0x4A, 0x6B, 0x2D);
const HEADER_OFF: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x3A);
const HEADER_OFF_TEXT: Color32 = Color32::from_rgb(0x77, 0x77, 0x77);
const TABLE_HEAD: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x3A);
const TABLE_TEXT: Color32 = Color32::from_rgb(0xE6, 0xE6, 0xE6);
const ROW_FILL: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x2A);
const ROW_ALT: Color32 = Color32::from_rgb(0x25, 0x25, 0x25);
const GRID: Color32 = Color32::from_rgb(0x44, 0x44, 0x44);
const SELECTED: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
/// `QColor(255, 100, 100)`: a target that is not in the map.
const MISSING: Color32 = Color32::from_rgb(255, 100, 100);
/// `QColor(255, 170, 60)`: an input or output the type does not have.
const UNKNOWN: Color32 = Color32::from_rgb(255, 170, 60);
const DISABLED_WORD: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
const PILL_FILL: Color32 = Color32::from_rgb(0x18, 0x23, 0x3a);
const PILL_TEXT: Color32 = Color32::from_rgb(0x6e, 0xa8, 0xfe);
const NOTE_TEXT: Color32 = Color32::from_rgb(0xf0, 0xf0, 0xf0);
const BUTTON_OFF_TEXT: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const BUTTON_OFF_FILL: Color32 = Color32::from_rgb(0x25, 0x25, 0x25);
const HELP_TEXT: Color32 = Color32::from_rgb(0x88, 0x88, 0x88);
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);

/// What the tab asked for this frame.
pub(crate) enum IoEdit {
    /// The I/O Enabled box: `update_object_prop('io_enabled', enabled)`
    /// (`_on_io_enabled_changed`), shared with the selection as any panel
    /// property edit is.
    Enabled(bool),
    /// A connection edit, one undo step.
    Apply(Command),
}

/// One table cell: its text, and the colour and tooltip `_refresh_table`
/// gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cell {
    pub text: String,
    pub colour: Option<Color32>,
    pub tip: Option<String>,
}

/// The I/O tab of the page on show.
#[derive(Default)]
pub(crate) struct IoTab {
    object: Option<ObjectRef>,
    /// An entity's `io_enabled`; `None` for a brush (it has no box).
    enabled: Option<bool>,
    /// The connections as stored, in order.
    conns: Vec<Value>,
    /// Output, Target, Input, Param, Delay of each.
    pub(crate) rows: Vec<[Cell; 5]>,
    /// `entity_output_names(entity)`: My Output's choices.
    outputs: Vec<String>,
    /// `entity_input_names(entity)`: the Available Inputs pills.
    pub(crate) inputs: Vec<String>,
    selected: Option<usize>,
    dialog: Option<Dialog>,
    /// The row a Remove is asking about.
    confirm: Option<usize>,
}

/// An id from a salt (`Id::new` is deprecated in this egui).
fn sid(salt: &str) -> Id {
    Id::NULL.with(egui::IdSalt::new(salt))
}

/// Python's `IO_REGISTRY` (the shipped plugins' types too), built once.
fn registry() -> &'static IoRegistry {
    static REG: std::sync::OnceLock<IoRegistry> = std::sync::OnceLock::new();
    REG.get_or_init(IoRegistry::with_shipped_plugins)
}

// ---------------------------------------------------------------------------
// The scene, as the dialog and the table read it
// ---------------------------------------------------------------------------

fn props_of(w: &World, o: ObjectRef) -> Option<&Map> {
    match o {
        ObjectRef::Brush(h) => w.brushes.record(h),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| &w.things.props[r]),
    }
}

/// A text property as Python's `.get(key, '')` reads it, `''` for a falsy
/// value.
fn text_of(p: &Map, key: &str) -> String {
    match p.get(key) {
        Some(Value::Str(s)) => s.clone(),
        Some(v) if v.truthy() => py_str(v),
        _ => String::new(),
    }
}

/// `_entity_name(entity)`: its current name, without changing it.
fn name_of(w: &World, o: ObjectRef) -> String {
    props_of(w, o)
        .map(|p| text_of(p, "name"))
        .unwrap_or_default()
}

fn id_of(w: &World, o: ObjectRef) -> String {
    props_of(w, o).map(|p| text_of(p, "id")).unwrap_or_default()
}

/// `get_entity_type_for_io(entity)`.
fn io_type_of(w: &World, o: ObjectRef) -> String {
    match (o, props_of(w, o)) {
        (ObjectRef::Brush(_), Some(p)) => entity_type_for_io(
            Some(EntityKind::Brush),
            Some(p),
            fio_geometry::kinds::solid_tool_kind(p),
        ),
        (ObjectRef::Thing(_), Some(p)) => {
            entity_type_for_io(Some(EntityKind::Thing), Some(p), None)
        }
        _ => "unknown".into(),
    }
}

/// `state.find_entity_by_name(name)`: brushes first, then entities.
fn find_by_name(w: &World, name: &str) -> Option<ObjectRef> {
    fio_app::console::find_by_name(w, name)
}

/// `state.find_entity_by_id(entity_id)`.
fn find_by_id(w: &World, id: &str) -> Option<ObjectRef> {
    if id.is_empty() {
        None
    } else {
        w.lookup_id(id)
    }
}

/// `GroupTarget`: a connection's target that is a group.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Group {
    name: String,
    /// The group's UUID; `""` for a brush group.
    id: String,
    pub(crate) members: Vec<ObjectRef>,
}

/// The scene as `engine.io_groups` reads it: visgroups, then brushes and
/// entities (an entity's `EntityRef` follows the brushes').
struct Scene<'a> {
    visgroups: Vec<fio_logic::groups::Visgroup>,
    brushes: Vec<(EntityRef, &'a Map)>,
    things: Vec<(EntityRef, &'a Map)>,
    nb: usize,
}

impl<'a> Scene<'a> {
    fn of(w: &'a World) -> Self {
        let nb = w.brushes.len();
        Scene {
            visgroups: w
                .level_value("visgroups")
                .map(fio_logic::groups::visgroups_from_json)
                .unwrap_or_default(),
            brushes: w
                .brushes
                .records
                .iter()
                .enumerate()
                .map(|(r, m)| (EntityRef(r as u32), m))
                .collect(),
            things: w
                .things
                .props
                .iter()
                .enumerate()
                .map(|(r, m)| (EntityRef((nb + r) as u32), m))
                .collect(),
            nb,
        }
    }
    fn groups(&self) -> GroupScene<'_> {
        GroupScene {
            visgroups: &self.visgroups,
            brushes: &self.brushes,
            things: &self.things,
        }
    }
    fn object(&self, w: &World, e: EntityRef) -> ObjectRef {
        let i = e.0 as usize;
        if i < self.nb {
            ObjectRef::Brush(w.brushes.handle(i))
        } else {
            ObjectRef::Thing(w.things.handle(i - self.nb))
        }
    }
}

/// `resolve_group_target(state, name, group_id)`: the visgroup whose UUID
/// is `group_id`, else the group called `name`.
pub(crate) fn resolve_group(w: &World, name: &str, group_id: &str) -> Option<Group> {
    let scene = Scene::of(w);
    let g = scene.groups();
    let (name, id, members) = if let Some(m) = g.members_by_id(group_id) {
        let n = g.group_name_of(group_id);
        (
            if n.is_empty() { name.to_string() } else { n },
            group_id.to_string(),
            m,
        )
    } else {
        let m = g.members_by_name(name)?;
        (name.to_string(), g.group_id_of(name), m)
    };
    Some(Group {
        name,
        id,
        members: members.into_iter().map(|e| scene.object(w, e)).collect(),
    })
}

/// What a connection's target resolves to.
#[derive(Clone, Debug, PartialEq)]
enum Resolved {
    Entity(ObjectRef),
    Group(Group),
}

/// `IOEditorWidget._resolve_connection_target`: as the runtime, entity
/// id, group id, entity name, group name.
fn resolve_connection_target(w: &World, c: &OutputConnection) -> Option<Resolved> {
    if !c.target_id.is_empty() {
        if let Some(o) = find_by_id(w, &c.target_id) {
            return Some(Resolved::Entity(o));
        }
        if let Some(g) = resolve_group(w, "", &c.target_id) {
            return Some(Resolved::Group(g));
        }
    }
    if !c.target_name.is_empty() {
        if let Some(o) = find_by_name(w, &c.target_name) {
            return Some(Resolved::Entity(o));
        }
        return resolve_group(w, &c.target_name, "").map(Resolved::Group);
    }
    None
}

/// `group_input_names(members)`.
fn group_inputs(w: &World, members: &[ObjectRef]) -> Vec<String> {
    let types: Vec<String> = members.iter().map(|&m| io_type_of(w, m)).collect();
    registry().group_input_names(types.iter().map(String::as_str))
}

use fio_app::logic_graph::{gui_io, input_names, output_names};

/// The connections of `o`, as stored (`get_connections`).
pub(crate) fn connections(w: &World, o: ObjectRef) -> Vec<Value> {
    match o {
        ObjectRef::Thing(h) => w
            .things
            .row(h)
            .map(|r| w.things.io[r].clone())
            .unwrap_or_default(),
        ObjectRef::Brush(h) => w
            .brushes
            .record(h)
            .and_then(|rec| {
                rec.get("io_connections")
                    .or_else(|| rec.get("_io_connections"))
            })
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    }
}

/// Names as the validator takes them.
fn defs(names: Vec<String>) -> Vec<fio_logic::registry::IoDef> {
    names
        .iter()
        .map(|n| fio_logic::registry::IoDef::new(n, "", ""))
        .collect()
}

// ---------------------------------------------------------------------------
// The table
// ---------------------------------------------------------------------------

/// One row of `IOEditorWidget._refresh_table`.
pub(crate) fn row_cells(w: &World, source: ObjectRef, conn: &Value) -> [Cell; 5] {
    let c =
        OutputConnection::from_value(conn).unwrap_or_else(|_| OutputConnection::new("", "", ""));
    let mut output = Cell {
        text: c.output_name.clone(),
        ..Default::default()
    };
    let resolved = resolve_connection_target(w, &c);
    let target = match &resolved {
        Some(Resolved::Group(g)) => {
            let mut tip = format!(
                "Group: {} member(s) receive this input; members without it ignore it",
                g.members.len()
            );
            if !g.id.is_empty() {
                tip += &format!("\nGroup ID: {}", g.id);
            }
            if !g.name.is_empty() && g.name != c.target_name {
                tip += &format!("\nResolved by ID (was '{}')", c.target_name);
            }
            let text = if g.name.is_empty() {
                c.target_name.clone()
            } else {
                g.name.clone()
            };
            Cell {
                text,
                colour: None,
                tip: Some(tip),
            }
        }
        Some(Resolved::Entity(o)) => {
            let current = name_of(w, *o);
            let tip = (!c.target_id.is_empty() && !current.is_empty() && current != c.target_name)
                .then(|| format!("Resolved by ID (was '{}')", c.target_name));
            let text = if current.is_empty() {
                c.target_name.clone()
            } else {
                current
            };
            Cell {
                text,
                colour: None,
                tip,
            }
        }
        None => Cell {
            text: c.target_name.clone(),
            colour: Some(MISSING),
            tip: Some("Target entity not found!".into()),
        },
    };
    // A connection naming an input the target does not accept is flagged
    // where the mistake was made.
    let mut input = Cell {
        text: c.input_name.clone(),
        ..Default::default()
    };
    let target_kind = match &resolved {
        None => ResolvedTarget::Missing,
        Some(Resolved::Entity(o)) => ResolvedTarget::Entity {
            io_type: io_type_of(w, *o),
            own_inputs: defs(gui_io(w, *o).0),
        },
        Some(Resolved::Group(g)) => ResolvedTarget::Group {
            name: g.name.clone(),
            member_types: g.members.iter().map(|&m| io_type_of(w, m)).collect(),
        },
    };
    let source_type = io_type_of(w, source);
    for (code, message) in validate_connection(
        registry(),
        &c,
        Some(&source_type),
        &defs(gui_io(w, source).1),
        &target_kind,
    ) {
        if code == PROBLEM_UNKNOWN_INPUT {
            input.colour = Some(UNKNOWN);
            input.tip = Some(message);
        } else if code == PROBLEM_UNKNOWN_OUTPUT {
            output.colour = Some(UNKNOWN);
            output.tip = Some(message);
        }
    }
    let param = Cell {
        text: if c.parameter.is_empty() {
            "-".into()
        } else {
            c.parameter.clone()
        },
        ..Default::default()
    };
    let mut delay = if c.delay > 0.0 {
        format!("{:.2}s", c.delay)
    } else {
        "-".into()
    };
    if c.fire_once {
        delay += " (once)";
    }
    [
        output,
        target,
        input,
        param,
        Cell {
            text: delay,
            ..Default::default()
        },
    ]
}

/// `MainWindow.validate_io_connections`: every broken connection in the
/// map, and every PathNode whose next node is not one; missing targets
/// first.
#[cfg(test)]
pub(crate) fn validation_report(w: &World) -> String {
    let scene = Scene::of(w);
    let conns: Vec<Vec<OutputConnection>> = scene
        .brushes
        .iter()
        .chain(&scene.things)
        .map(|&(e, _)| {
            connections(w, scene.object(w, e))
                .iter()
                .map(|c| {
                    OutputConnection::from_value(c)
                        .unwrap_or_else(|_| OutputConnection::new("", "", ""))
                })
                .collect()
        })
        .collect();
    fn scene_entities<'a>(
        objects: &[(EntityRef, &'a Map)],
        kind: EntityKind,
        conns: &'a [Vec<OutputConnection>],
    ) -> Vec<SceneEntity<'a>> {
        objects
            .iter()
            .map(|&(entity, props)| SceneEntity {
                entity,
                kind,
                props,
                connections: &conns[entity.0 as usize],
                solid_tool: (kind == EntityKind::Brush)
                    .then(|| fio_geometry::kinds::solid_tool_kind(props))
                    .flatten(),
            })
            .collect()
    }
    let brushes = scene_entities(&scene.brushes, EntityKind::Brush, &conns);
    let things = scene_entities(&scene.things, EntityKind::Thing, &conns);
    let report = validate_all_scene_connections(
        registry(),
        &brushes,
        &things,
        Some(&scene.groups()),
        &|e| {
            let (inputs, outputs) = gui_io(w, scene.object(w, e));
            (defs(inputs), defs(outputs))
        },
    );
    let name = |e: EntityRef, unnamed: &str| {
        props_of(w, scene.object(w, e))
            .and_then(|p| p.get("name"))
            .map_or_else(|| unnamed.to_string(), py_str)
    };
    let (mut lines, mut rest) = (Vec::new(), Vec::new());
    for p in &report.io_problems {
        let output = &conns[p.source.0 as usize][p.connection].output_name;
        let line = format!("  {}.{} {}", name(p.source, "?"), output, p.message);
        if p.code == PROBLEM_MISSING_TARGET {
            lines.push(line);
        } else {
            rest.push(line);
        }
    }
    lines.append(&mut rest);
    for p in &report.pathnode_problems {
        lines.push(format!(
            "PathNode '{}': {}",
            name(p.source, "<unnamed PathNode>"),
            p.message
        ));
    }
    format!(
        "{} of {} connection(s) have problems{}{}",
        lines.len(),
        report.total(),
        if lines.is_empty() { "." } else { ":\n\n" },
        lines.join("\n")
    )
}

impl IoTab {
    /// The tab for `o` as it is in `w` (`_create_io_tab_for_thing` /
    /// `_create_io_tab_for_brush`).
    pub(crate) fn build(w: &World, o: ObjectRef) -> IoTab {
        let conns = connections(w, o);
        let enabled = match o {
            // `bool(thing.properties.get('io_enabled', True))`.
            ObjectRef::Thing(_) => Some(
                props_of(w, o)
                    .and_then(|p| p.get("io_enabled"))
                    .map_or(true, Value::truthy),
            ),
            ObjectRef::Brush(_) => None,
        };
        IoTab {
            object: Some(o),
            enabled,
            rows: conns.iter().map(|c| row_cells(w, o, c)).collect(),
            conns,
            outputs: output_names(w, o),
            inputs: input_names(w, o),
            ..Default::default()
        }
    }

    /// The tab built again for the same object: an open dialog stays open.
    /// The table's selection goes, as `_refresh_table` clears it.
    pub(crate) fn keep_from(&mut self, old: IoTab) {
        if old.object.is_some() && old.object == self.object {
            self.dialog = old.dialog;
            self.confirm = old.confirm.filter(|&r| r < self.conns.len());
        }
    }

    /// The GUI Editor's Actions > Add...: the dialog for a new connection
    /// from `output` (`GuiEditorWindow._add_connection`), drawn by
    /// [`dialog`].
    pub(crate) fn open_add(&mut self, w: &World, output: &str) {
        let mut d = Dialog::open(w, self, None);
        d.output = output.into();
        self.dialog = Some(d);
    }

    pub(crate) fn dialog_open(&self) -> bool {
        self.dialog.is_some()
    }

    fn is_enabled(&self) -> bool {
        self.enabled != Some(false)
    }

    /// `object`'s connections become `list`, as one step.
    fn apply(
        &self,
        label: &str,
        list: Vec<Value>,
        name_target: Option<(ObjectRef, String)>,
    ) -> Option<IoEdit> {
        Some(IoEdit::Apply(Command::EditConnections {
            object: self.object?,
            label: label.into(),
            connections: list,
            name_target,
        }))
    }

    /// `_copy_selected`: the row again, at the end.
    fn copy_row(&self, row: usize) -> Option<IoEdit> {
        let original = self.conns.get(row)?;
        let copy = match OutputConnection::from_value(original) {
            Ok(c) => Value::Object(c.to_dict()),
            Err(_) => original.clone(),
        };
        let mut list = self.conns.clone();
        list.push(copy);
        self.apply("Copy Output", list, None)
    }

    /// `_remove_selected`, once confirmed.
    fn remove_row(&self, row: usize) -> Option<IoEdit> {
        if row >= self.conns.len() {
            return None;
        }
        let mut list = self.conns.clone();
        list.remove(row);
        self.apply("Remove Output", list, None)
    }
}

// ---------------------------------------------------------------------------
// The dialog's data (`IOConnectionDialog`)
// ---------------------------------------------------------------------------

/// An entity picked from the Target drop-down
/// (`_set_target_from_entity`).
#[derive(Clone, Debug, PartialEq)]
struct Picked {
    object: ObjectRef,
    /// Its name, or the one it gets (`_ensure_entity_named`).
    name: String,
    /// Whether it was unnamed: the name is given to it with the edit.
    assign: bool,
}

/// A line of the Target drop-down (`_show_target_dropdown`).
#[derive(Clone, Debug, PartialEq)]
enum MenuLine {
    Section(&'static str),
    Separator,
    Entity {
        label: String,
        object: ObjectRef,
    },
    Group {
        label: String,
        tip: String,
        name: String,
        id: String,
    },
    Empty,
}

/// `IOConnectionDialog`'s fields and what they offer.
pub(crate) struct Dialog {
    /// The row being edited; `None` adds one.
    editing: Option<usize>,
    existing: Option<OutputConnection>,
    pub(crate) output: String,
    pub(crate) target: String,
    pub(crate) input: String,
    pub(crate) param: String,
    pub(crate) delay: f64,
    pub(crate) fire_once: bool,
    picked: Option<Picked>,
    /// `(group UUID, name)` of a group picked from the drop-down.
    picked_group: Option<(String, String)>,
    /// The Target text the input choices were made for.
    inputs_for: String,
    pub(crate) input_options: Vec<String>,
    /// `_get_all_entity_names()`: the Target field's completer.
    names: Vec<String>,
    /// The completer's matches, and the text they are for.
    matches: Vec<String>,
    matches_for: String,
    completer_open: bool,
    /// The row the arrow keys are on.
    completer_at: Option<usize>,
    completer_rect: Option<Rect>,
    menu: Vec<MenuLine>,
    /// A "Validation Error" message on show.
    warning: Option<&'static str>,
}

/// `_ADJECTIVES` / `_NOUNS`: an unnamed target's name.
const ADJECTIVES: [&str; 43] = [
    "red", "blue", "green", "dark", "bright", "old", "new", "big", "small", "fast", "slow", "hot",
    "cold", "wild", "calm", "sharp", "soft", "hard", "deep", "high", "low", "near", "far", "left",
    "right", "front", "back", "inner", "outer", "upper", "lower", "main", "side", "alpha", "beta",
    "gamma", "delta", "prime", "mega", "super", "ultra", "hyper", "nano",
];
const NOUNS: [&str; 51] = [
    "door", "gate", "lift", "mover", "block", "panel", "plate", "switch", "button", "lever",
    "valve", "hatch", "cover", "shield", "barrier", "wall", "floor", "ceiling", "ramp", "stairs",
    "bridge", "tunnel", "box", "crate", "chest", "locker", "cabinet", "shelf", "rack", "light",
    "lamp", "beacon", "torch", "flare", "spark", "glow", "unit", "node", "hub", "core", "center",
    "point", "spot", "zone", "sector", "region", "area", "cell", "chunk", "piece", "part",
];

/// `_generate_random_name()`: `'red_door_42'`.
fn random_name() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    let x = h.finish();
    let adj = ADJECTIVES[(x % ADJECTIVES.len() as u64) as usize];
    let noun = NOUNS[((x >> 16) % NOUNS.len() as u64) as usize];
    format!("{adj}_{noun}_{}", 1 + (x >> 32) % 999)
}

/// `QDoubleSpinBox(range 0..999, decimals 2).setValue(v)`: clamped and
/// rounded to the shown decimals.
fn spin_value(v: f64) -> f64 {
    (v.clamp(0.0, 999.0) * 100.0).round() / 100.0
}

impl Dialog {
    /// The dialog for a new connection (`existing` `None`) or for row
    /// `editing` (`_populate_from_connection`).
    fn open(w: &World, tab: &IoTab, editing: Option<usize>) -> Dialog {
        let existing = editing
            .and_then(|r| tab.conns.get(r))
            .and_then(|v| OutputConnection::from_value(v).ok());
        let mut d = Dialog {
            editing,
            existing: existing.clone(),
            // An empty combo given items shows the first.
            output: tab.outputs.first().cloned().unwrap_or_default(),
            target: String::new(),
            input: String::new(),
            param: String::new(),
            delay: 0.0,
            fire_once: false,
            picked: None,
            picked_group: None,
            inputs_for: String::new(),
            input_options: Vec::new(),
            names: all_entity_names(w),
            matches: Vec::new(),
            matches_for: String::new(),
            completer_open: false,
            completer_at: None,
            completer_rect: None,
            menu: target_menu(w),
            warning: None,
        };
        if let Some(c) = existing {
            d.output = c.output_name.clone();
            d.target = c.target_name.clone();
            // What its UUID names now, under its present name: an edit of
            // the delay alone must not aim the wire at whatever else has
            // the name (Python looks the stored name up again).
            if let Some(o) = find_by_id(w, &c.target_id) {
                let name = name_of(w, o);
                if !name.is_empty() {
                    d.target = name;
                }
                d.picked = Some(Picked {
                    object: o,
                    name: d.target.clone(),
                    assign: false,
                });
            } else if let Some(g) = Some(&c.target_id)
                .filter(|id| !id.is_empty())
                .and_then(|id| resolve_group(w, "", id))
            {
                if !g.name.is_empty() {
                    d.target = g.name;
                }
                d.picked_group = Some((g.id, d.target.clone()));
            }
            d.update_input_options(w);
            d.input = c.input_name.clone();
            d.param = c.parameter.clone();
            d.delay = spin_value(c.delay);
            d.fire_once = c.fire_once;
        }
        d
    }

    /// `_update_input_options(target_name)`, run when the Target text
    /// changed: the choices for what it names, the first of them shown
    /// (`clear()` then `addItems()` on an editable combo).
    fn update_input_options(&mut self, w: &World) {
        let text = self.target.clone();
        // Hand-edited away from what was picked: resolve by name instead.
        if self.picked.as_ref().is_some_and(|p| p.name != text) {
            self.picked = None;
        }
        if self.picked_group.as_ref().is_some_and(|g| g.1 != text) {
            self.picked_group = None;
        }
        self.inputs_for = text.clone();
        self.input_options.clear();
        if !text.is_empty() {
            let entity = self
                .picked
                .as_ref()
                .map(|p| p.object)
                .or_else(|| find_by_name(w, &text))
                .or_else(|| find_by_id(w, &text));
            if let Some(o) = entity {
                self.input_options = input_names(w, o);
            } else if let Some(g) = self.typed_group(w, &text) {
                // A group: every input some member accepts.
                self.input_options = group_inputs(w, &g.members);
            }
        }
        self.input = self.input_options.first().cloned().unwrap_or_default();
    }

    /// `_typed_group(text)`: the group picked from the drop-down, else a
    /// pasted group UUID, else a group name.
    fn typed_group(&self, w: &World, text: &str) -> Option<Group> {
        if text.is_empty() {
            return None;
        }
        if let Some((id, name)) = &self.picked_group {
            if name == text {
                if let Some(g) = resolve_group(w, text, id) {
                    return Some(g);
                }
            }
        }
        resolve_group(w, text, text)
    }

    /// `_set_target_from_entity(entity)`.
    fn pick_entity(&mut self, w: &World, o: ObjectRef) {
        let own = name_of(w, o);
        let (name, assign) = if own.is_empty() {
            (random_name(), true)
        } else {
            (own, false)
        };
        self.picked = Some(Picked {
            object: o,
            name: name.clone(),
            assign,
        });
        self.picked_group = None;
        self.target = name;
        self.update_input_options(w);
    }

    /// `_set_target_group(name, group_id)`.
    fn pick_group(&mut self, w: &World, name: &str, id: &str) {
        self.picked = None;
        self.picked_group = Some((id.to_string(), name.to_string()));
        self.target = name.to_string();
        self.update_input_options(w);
    }

    /// `_validate_and_accept`: the warning to show, if any.
    fn invalid(&self) -> Option<&'static str> {
        if py_strip(&self.output).is_empty() {
            Some("Please select an output.")
        } else if py_strip(&self.target).is_empty() {
            Some("Please enter a target entity name.")
        } else if py_strip(&self.input).is_empty() {
            Some("Please select a target input.")
        } else {
            None
        }
    }

    /// `_resolve_target(typed)`: `(target_name, target_id)`, the UUID of
    /// whatever the field resolves to.
    fn resolve_target(&self, w: &World, typed: &str) -> (String, String) {
        // 1. The entity picked from the drop-down.
        if let Some(p) = self.picked.as_ref().filter(|p| p.name == typed) {
            return (typed.to_string(), id_of(w, p.object));
        }
        if !typed.is_empty() {
            // 2. By name.
            if let Some(o) = find_by_name(w, typed) {
                return (typed.to_string(), id_of(w, o));
            }
            // 3. The text is itself a UUID: the entity's real name shown.
            if let Some(o) = find_by_id(w, typed) {
                let real = name_of(w, o);
                return (
                    if real.is_empty() {
                        typed.to_string()
                    } else {
                        real
                    },
                    typed.to_string(),
                );
            }
        }
        let existing = self.existing.as_ref().filter(|e| e.target_name == typed);
        // 3b. A group: its UUID is stored, so renaming it keeps the wire.
        if let Some(g) = self.typed_group(w, typed) {
            if let (Some(e), true) = (existing, g.id.is_empty()) {
                return (typed.to_string(), e.target_id.clone());
            }
            return (g.name, g.id);
        }
        // 4. Editing, the field unchanged: what the connection had.
        if let Some(e) = existing {
            return (typed.to_string(), e.target_id.clone());
        }
        (typed.to_string(), String::new())
    }

    /// `get_connection()`, as its `to_dict()`.
    fn connection(&self, w: &World) -> Value {
        let typed = py_strip(&self.target).to_string();
        let (target_name, target_id) = self.resolve_target(w, &typed);
        let c = OutputConnection::new(py_strip(&self.output), &target_name, py_strip(&self.input))
            .with_parameter(&self.param)
            .with_delay(spin_value(self.delay))
            .with_fire_once(self.fire_once)
            .with_target_id(&target_id);
        Value::Object(c.to_dict())
    }

    /// The picked target to name with the edit: only when it is what the
    /// connection names.
    fn name_target(&self, typed: &str) -> Option<(ObjectRef, String)> {
        self.picked
            .as_ref()
            .filter(|p| p.assign && p.name == typed)
            .map(|p| (p.object, p.name.clone()))
    }

    /// The completer's matches for the Target text: case-insensitive
    /// prefix (`QCompleter`), worked out when the text changes.
    fn refresh_matches(&mut self) {
        if self.matches_for == self.target {
            return;
        }
        self.matches_for = self.target.clone();
        let lower = self.target.to_lowercase();
        self.matches = if lower.is_empty() {
            Vec::new()
        } else {
            let mut seen = std::collections::HashSet::new();
            self.names
                .iter()
                .filter(|n| n.to_lowercase().starts_with(&lower) && seen.insert(n.as_str()))
                .cloned()
                .collect()
        };
        // A lone exact match is not offered (the field already says it).
        if self.matches.len() == 1 && self.matches[0] == self.target {
            self.matches.clear();
        }
    }
}

/// `_get_all_entity_names()`: brush names, entity names, then the group
/// names not already among them.
fn all_entity_names(w: &World) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for b in &w.brushes.records {
        let n = text_of(b, "name");
        if !n.is_empty() {
            names.push(n);
        }
    }
    for p in &w.things.props {
        let n = text_of(p, "name");
        if !n.is_empty() {
            names.push(n);
        }
    }
    let scene = Scene::of(w);
    for g in scene.groups().group_names() {
        if !names.contains(&g) {
            names.push(g);
        }
    }
    names
}

/// `_show_target_dropdown`'s menu: door and mover brushes, the sections,
/// every entity, then the groups, each sorted by what it shows.
fn target_menu(w: &World) -> Vec<MenuLine> {
    let mut doors: Vec<(String, ObjectRef, &str)> = Vec::new();
    let mut sections: Vec<(String, ObjectRef, &str)> = Vec::new();
    for (r, b) in w.brushes.records.iter().enumerate() {
        let flag = |k: &str| b.get(k).is_some_and(Value::truthy);
        let section = flag("is_section");
        if section || flag("is_door") || flag("is_mover") {
            let kind = match (section, flag("is_door")) {
                (true, _) => "section",
                (_, true) => "door",
                _ => "mover",
            };
            let name = text_of(b, "name");
            let shown = if name.is_empty() {
                format!("<unnamed {kind}>")
            } else {
                name
            };
            let of = if section { &mut sections } else { &mut doors };
            of.push((shown, ObjectRef::Brush(w.brushes.handle(r)), kind));
        }
    }
    let mut things: Vec<(String, ObjectRef, String)> = Vec::new();
    for (r, p) in w.things.props.iter().enumerate() {
        let kind = match p.get("type") {
            Some(v) => py_str(v),
            None => "thing".into(),
        };
        let name = text_of(p, "name");
        let shown = if name.is_empty() {
            format!("<unnamed {kind}>")
        } else {
            name
        };
        things.push((shown, ObjectRef::Thing(w.things.handle(r)), kind));
    }
    doors.sort_by_key(|d| d.0.to_lowercase());
    sections.sort_by_key(|s| s.0.to_lowercase());
    things.sort_by_key(|t| t.0.to_lowercase());
    let mut menu = Vec::new();
    for (title, brushes) in [("DOOR / MOVER BRUSHES", &doors), ("SECTIONS", &sections)] {
        if brushes.is_empty() {
            continue;
        }
        if !menu.is_empty() {
            menu.push(MenuLine::Separator);
        }
        menu.push(MenuLine::Section(title));
        for (shown, object, kind) in brushes {
            menu.push(MenuLine::Entity {
                label: format!("{shown}  [{kind}]"),
                object: *object,
            });
        }
    }
    if !menu.is_empty() && !things.is_empty() {
        menu.push(MenuLine::Separator);
    }
    if !things.is_empty() {
        menu.push(MenuLine::Section("ENTITIES (THINGS)"));
        for (shown, object, kind) in &things {
            menu.push(MenuLine::Entity {
                label: format!("{shown}  [{kind}]"),
                object: *object,
            });
        }
    }
    let scene = Scene::of(w);
    let mut groups = scene.groups().groups();
    if !groups.is_empty() {
        if !menu.is_empty() {
            menu.push(MenuLine::Separator);
        }
        menu.push(MenuLine::Section("GROUPS"));
        groups.sort_by_key(|g| g.1.to_lowercase());
        for (id, name) in groups {
            let count = resolve_group(w, &name, &id)
                .map(|g| g.members.len())
                .unwrap_or(0);
            let mut tip = "Sends the input to every member; members without that input ignore it."
                .to_string();
            if !id.is_empty() {
                tip += &format!("\nGroup ID: {id}");
            }
            menu.push(MenuLine::Group {
                label: format!("{name}  [group: {count}]"),
                tip,
                name,
                id,
            });
        }
    }
    if menu.is_empty() {
        menu.push(MenuLine::Empty);
    }
    menu
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// The tab. `w` is read only when the dialog opens or its Target text
/// changes.
pub(crate) fn draw(ui: &mut egui::Ui, tab: &mut IoTab, w: &World) -> Vec<IoEdit> {
    let mut edits = Vec::new();
    let enabled = tab.is_enabled();
    // I/O participation, above the rest (an entity's tab only).
    if let Some(on) = tab.enabled {
        if crate::props_ui::check(ui, "I/O Enabled", on, true)
            .on_hover_text("When disabled, this entity does not send or receive entity I/O events.")
            .clicked()
        {
            edits.push(IoEdit::Enabled(!on));
        }
        ui.add_space(2.0);
    }
    banner(
        ui,
        "Output Connections",
        if enabled { HEADER_OUT } else { HEADER_OFF },
        enabled,
    );
    ui.add_space(4.0);
    if !enabled {
        disabled_word(ui);
    } else {
        table(ui, tab, w, &mut edits);
    }
    ui.add_space(4.0);
    buttons(ui, tab, w, enabled, &mut edits);
    ui.add_space(4.0);
    banner(
        ui,
        "Available Inputs (for targeting)",
        if enabled { HEADER_IN } else { HEADER_OFF },
        enabled,
    );
    ui.add_space(2.0);
    pills(ui, &tab.inputs);
    if tab.dialog.is_some() {
        edits.extend(dialog(ui.ctx(), tab, w));
    }
    if let Some(row) = tab.confirm {
        if let Some(e) = confirm_remove(ui.ctx(), tab, row) {
            edits.push(e);
        }
    }
    edits
}

/// A section's header: a full-width band, bold text, padding 6 by 8.
fn banner(ui: &mut egui::Ui, title: &str, fill: Color32, on: bool) {
    let f = crate::qt::bold(ui);
    let h = (f.size * 1.3 + 12.0).round();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(r, 0.0, fill);
    ui.painter().text(
        pos2(r.min.x + 8.0, r.center().y),
        Align2::LEFT_CENTER,
        title,
        f,
        if on { Color32::WHITE } else { HEADER_OFF_TEXT },
    );
}

/// `_DisabledWord`: the big "Disabled" in place of the table, 6 px under
/// the header, as tall as the word.
fn disabled_word(ui: &mut egui::Ui) {
    let f = FontId::proportional(64.0);
    let galley = ui
        .painter()
        .layout_no_wrap("Disabled".into(), f, DISABLED_WORD);
    // The capitals' height: about 0.72 of the font size.
    let cap = 64.0 * 0.72;
    let (r, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), 6.0 + cap + 12.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, ROW_FILL);
    // The galley's top is the line's top; its capitals start below that.
    let line_h = galley.size().y;
    let top = r.min.y + 6.0 - (line_h - cap) * 0.55;
    let x = r.center().x - galley.size().x / 2.0;
    ui.painter()
        .with_clip_rect(r)
        .galley(pos2(x, top), galley, DISABLED_WORD);
}

/// The Output Connections table: Output, Target, Input, Param, Delay;
/// one row selected; a double click edits it; the right button opens the
/// context menu.
fn table(ui: &mut egui::Ui, tab: &mut IoTab, w: &World, edits: &mut Vec<IoEdit>) {
    const HEADS: [&str; 5] = ["Output", "Target", "Input", "Param", "Delay"];
    let f = crate::qt::font(ui);
    let fb = crate::qt::bold(ui);
    let row_h = (f.size * 1.2 + 12.0).round();
    let head_h = (fb.size * 1.2 + 10.0).round();
    let width = ui.available_width();
    // Param and Delay fit their contents; the rest share what is left.
    let fit = |c: usize, ui: &egui::Ui| -> f32 {
        let mut wmax = crate::qt::text_width(ui, HEADS[c], &fb) + 12.0;
        for row in &tab.rows {
            wmax = wmax.max(crate::qt::text_width(ui, &row[c].text, &f) + 14.0);
        }
        wmax
    };
    let w3 = fit(3, ui);
    let w4 = fit(4, ui);
    let stretch = ((width - w3 - w4) / 3.0).max(40.0);
    let widths = [
        stretch,
        stretch,
        stretch,
        w3,
        (width - 3.0 * stretch - w3).max(w4),
    ];
    let h = head_h + row_h * tab.rows.len() as f32 + 2.0;
    let (area, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    let p = ui.painter().clone();
    p.rect_filled(area, 0.0, ROW_FILL);
    let mut x = area.min.x + 1.0;
    let cols: Vec<(f32, f32)> = widths
        .iter()
        .map(|cw| {
            let c = (x, *cw);
            x += cw;
            c
        })
        .collect();
    for (c, (cx, cw)) in cols.iter().enumerate() {
        let r = Rect::from_min_size(pos2(*cx, area.min.y + 1.0), vec2(*cw, head_h));
        p.rect_filled(r, 0.0, TABLE_HEAD);
        p.rect_stroke(r, 0.0, Stroke::new(1.0, ROW_FILL), StrokeKind::Inside);
        p.with_clip_rect(r).text(
            r.center(),
            Align2::CENTER_CENTER,
            HEADS[c],
            fb.clone(),
            TABLE_TEXT,
        );
    }
    let rows_top = area.min.y + 1.0 + head_h;
    let row_at = |y: f32| -> Option<usize> {
        let i = ((y - rows_top) / row_h).floor();
        (i >= 0.0 && (i as usize) < tab.rows.len()).then_some(i as usize)
    };
    // Any button selects the row under it (Qt's item views do).
    let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
    if resp.clicked() || resp.secondary_clicked() || resp.double_clicked() {
        if let Some(pp) = pointer {
            tab.selected = row_at(pp.y);
        }
    }
    let hovered = resp
        .hover_pos()
        .and_then(|pp| row_at(pp.y).map(|r| (r, pp)));
    for (i, row) in tab.rows.iter().enumerate() {
        let y = rows_top + row_h * i as f32;
        let sel = tab.selected == Some(i);
        for (c, (cx, cw)) in cols.iter().enumerate() {
            let r = Rect::from_min_size(pos2(*cx, y), vec2(*cw, row_h));
            let fill = if sel {
                SELECTED
            } else if i % 2 == 1 {
                ROW_ALT
            } else {
                ROW_FILL
            };
            p.rect_filled(r, 0.0, fill);
            p.rect_stroke(r, 0.0, Stroke::new(1.0, GRID), StrokeKind::Inside);
            let colour = if sel {
                Color32::BLACK
            } else {
                row[c].colour.unwrap_or(TABLE_TEXT)
            };
            p.with_clip_rect(r.shrink(1.0)).text(
                pos2(r.min.x + 6.0, r.center().y),
                Align2::LEFT_CENTER,
                &row[c].text,
                f.clone(),
                colour,
            );
        }
    }
    // The tooltip of the cell under the pointer.
    if let Some((i, pp)) = hovered {
        let c = cols
            .iter()
            .position(|(cx, cw)| pp.x >= *cx && pp.x < cx + cw);
        if let Some(tip) = c.and_then(|c| tab.rows[i][c].tip.clone()) {
            resp.clone().on_hover_text(tip);
        }
    }
    if resp.double_clicked() && tab.selected.is_some() && tab.dialog.is_none() {
        tab.dialog = Some(Dialog::open(w, tab, tab.selected));
    }
    // `_show_context_menu`.
    let mut open = None;
    let mut action: Option<IoEdit> = None;
    resp.context_menu(|ui| {
        crate::qt::menu(ui);
        if ui.button("Add Connection...").clicked() {
            open = Some(None);
            ui.close();
        }
        if let Some(row) = tab.selected {
            if ui.button("Edit...").clicked() {
                open = Some(Some(row));
                ui.close();
            }
            if ui.button("Duplicate").clicked() {
                action = tab.copy_row(row);
                ui.close();
            }
            ui.separator();
            if ui.button("Remove").clicked() {
                tab.confirm = Some(row);
                ui.close();
            }
        }
        crate::qt::menu_strip(ui, crate::qt::MENU_STRIP);
    });
    if let Some(editing) = open {
        tab.dialog = Some(Dialog::open(w, tab, editing));
    }
    edits.extend(action);
}

/// A `QPushButton` the I/O tab's style greys out when disabled.
fn push_button(ui: &mut egui::Ui, r: Rect, id: Id, text: &str, enabled: bool) -> bool {
    if enabled {
        return crate::qt::button(ui, r, id, text, false).clicked();
    }
    let p = ui.painter();
    p.rect_filled(r, 0.0, BUTTON_OFF_FILL);
    p.rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, BUTTON_OFF_TEXT),
        StrokeKind::Inside,
    );
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        crate::qt::font(ui),
        BUTTON_OFF_TEXT,
    );
    false
}

/// Add, Edit, Remove, Copy: the last three need a selected row.
fn buttons(ui: &mut egui::Ui, tab: &mut IoTab, w: &World, enabled: bool, edits: &mut Vec<IoEdit>) {
    let f = crate::qt::font(ui);
    let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let mut x = strip.min.x;
    let has = enabled && tab.selected.is_some();
    for (text, on) in [
        ("Add", enabled),
        ("Edit", has),
        ("Remove", has),
        ("Copy", has),
    ] {
        let bw = crate::qt::text_width(ui, text, &f) + 28.0;
        let r = Rect::from_min_size(pos2(x, strip.min.y), vec2(bw, 28.0));
        x += bw + 4.0;
        if !push_button(ui, r, ui.make_persistent_id(("io-button", text)), text, on) {
            continue;
        }
        match (text, tab.selected) {
            ("Add", _) => tab.dialog = Some(Dialog::open(w, tab, None)),
            ("Edit", Some(row)) => tab.dialog = Some(Dialog::open(w, tab, Some(row))),
            ("Remove", Some(row)) => tab.confirm = Some(row),
            ("Copy", Some(row)) => edits.extend(tab.copy_row(row)),
            _ => {}
        }
    }
}

/// `IOInputsWidget`'s pills, wrapped onto as many rows as they need (or
/// "No inputs defined").
fn pills(ui: &mut egui::Ui, names: &[String]) {
    let fb = crate::qt::bold(ui);
    let width = ui.available_width();
    let pill_h = (fb.size * 1.2 + 8.0).round();
    // Lay out first, then allocate the height they took.
    let mut spots: Vec<(f32, f32, f32)> = Vec::new();
    let (mut x, mut y) = (8.0, 8.0);
    for n in names {
        let pw = crate::qt::text_width(ui, n, &fb) + 24.0;
        if x > 8.0 && x + pw > width - 8.0 {
            x = 8.0;
            y += pill_h + 6.0;
        }
        spots.push((x, y, pw));
        x += pw + 6.0;
    }
    let note = names.is_empty();
    let h = if note {
        8.0 + pill_h + 8.0
    } else {
        y + pill_h + 8.0
    };
    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 0.0, ROW_FILL);
    for (n, (px, py, pw)) in names.iter().zip(spots) {
        let pr = Rect::from_min_size(pos2(r.min.x + px, r.min.y + py), vec2(pw, pill_h));
        p.rect_filled(pr, 0.0, PILL_FILL);
        p.text(pr.center(), Align2::CENTER_CENTER, n, fb.clone(), PILL_TEXT);
    }
    if note {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            "No inputs defined",
            0.0,
            egui::TextFormat {
                font_id: crate::qt::font(ui),
                color: NOTE_TEXT,
                italics: true,
                ..Default::default()
            },
        );
        let g = ui.painter().layout_job(job);
        let at = pos2(r.min.x + 8.0, r.center().y - g.size().y / 2.0);
        ui.painter().galley(at, g, NOTE_TEXT);
    }
}

/// An editable `QComboBox`: a text field and a drop-down of `options`
/// (the Target Input's drop-down is a wide orange one).
pub(crate) fn editable_combo(
    ui: &mut egui::Ui,
    id: Id,
    text: &mut String,
    options: &[String],
    width: f32,
    orange: bool,
) -> egui::Response {
    let q = crate::qt::p();
    let (r, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let drop_w = if orange { 30.0 } else { 22.0 };
    let drop = Rect::from_min_max(pos2(r.max.x - drop_w, r.min.y), r.max);
    let field = Rect::from_min_max(r.min, pos2(drop.min.x, r.max.y));
    let te = ui.put(
        field,
        egui::TextEdit::singleline(text)
            .id(id.with("edit"))
            .margin(vec2(8.0, 5.0))
            .desired_width(field.width()),
    );
    let b = ui.interact(drop, id.with("drop"), Sense::click());
    let p = ui.painter();
    if orange {
        p.rect_filled(
            drop,
            0.0,
            if b.hovered() {
                Color32::from_rgb(0xF5, 0x8B, 0x1a)
            } else {
                ORANGE
            },
        );
        let c = drop.center();
        let tri = vec![
            pos2(c.x - 8.0, c.y - 5.0),
            pos2(c.x + 8.0, c.y - 5.0),
            pos2(c.x, c.y + 7.0),
        ];
        let colour = if b.hovered() {
            Color32::from_gray(0xee)
        } else {
            Color32::WHITE
        };
        p.add(egui::Shape::convex_polygon(tri, colour, Stroke::NONE));
    } else {
        p.rect_filled(drop, 0.0, if b.hovered() { q.field_hover } else { q.field });
        let c = drop.center();
        p.line(
            vec![
                pos2(c.x - 5.0, c.y - 2.5),
                pos2(c.x, c.y + 2.5),
                pos2(c.x + 5.0, c.y - 2.5),
            ],
            Stroke::new(2.0, q.dim),
        );
    }
    egui::Popup::menu(&b)
        .id(id.with("popup"))
        .width(width)
        .gap(2.0)
        .frame(
            egui::Frame::NONE
                .fill(q.popup)
                .stroke(Stroke::new(1.0, q.popup_border))
                .inner_margin(4.0),
        )
        .show(|ui| {
            ui.set_min_width(width - 8.0);
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for o in options {
                        let (row, rr) =
                            ui.allocate_exact_size(vec2(width - 8.0, 24.0), Sense::click());
                        let sel = rr.hovered()
                            || (*o == *text && !ui.rect_contains_pointer(ui.min_rect()));
                        if sel {
                            ui.painter().rect_filled(row, 0.0, q.select);
                        }
                        ui.painter().text(
                            pos2(row.min.x + 8.0, row.center().y),
                            Align2::LEFT_CENTER,
                            o,
                            crate::qt::font(ui),
                            if sel { Color32::WHITE } else { q.text },
                        );
                        if rr.clicked() {
                            *text = o.clone();
                            ui.close();
                        }
                    }
                });
        });
    te
}

/// `IOConnectionDialog`, modal: OK validates and sends the edit.
pub(crate) fn dialog(ctx: &egui::Context, tab: &mut IoTab, w: &World) -> Option<IoEdit> {
    let Some(mut d) = tab.dialog.take() else {
        return None;
    };
    let title = if d.editing.is_some() {
        "Edit Output Connection"
    } else {
        "Add Output Connection"
    };
    let mut result: Option<bool> = None;
    let completer_was_open = d.completer_open;
    let modal = egui::Modal::new(sid("io-connection-dialog")).show_dialog(ctx, |ui| {
        ui.set_min_width(450.0);
        ui.label(
            egui::RichText::new(title)
                .strong()
                .size(crate::qt::font(ui).size + 2.0),
        );
        ui.add_space(10.0);
        let field_w = 300.0;
        egui::Grid::new("io-dialog-form")
            .num_columns(2)
            .spacing(vec2(10.0, 8.0))
            .show(ui, |ui| {
                ui.label("My Output:");
                editable_combo(
                    ui,
                    sid("io-output"),
                    &mut d.output,
                    &tab.outputs,
                    field_w,
                    false,
                );
                ui.end_row();

                ui.label("Target Entity:");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let id = sid("io-target");
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut d.target)
                            .id(id)
                            .hint_text("Target entity name or UUID...")
                            .margin(vec2(8.0, 5.0))
                            .desired_width(field_w - 32.0),
                    );
                    if te.changed() {
                        d.completer_open = true;
                        d.completer_at = None;
                    }
                    let (br, b) =
                        ui.allocate_exact_size(vec2(28.0, te.rect.height()), Sense::click());
                    let q = crate::qt::p();
                    ui.painter().rect_filled(
                        br,
                        0.0,
                        if b.hovered() { q.field_hover } else { q.field },
                    );
                    let c = br.center();
                    let tri = vec![
                        pos2(c.x - 5.0, c.y - 3.0),
                        pos2(c.x + 5.0, c.y - 3.0),
                        pos2(c.x, c.y + 4.0),
                    ];
                    ui.painter()
                        .add(egui::Shape::convex_polygon(tri, q.text, Stroke::NONE));
                    let b = b.on_hover_text("Click to show all entities in the world");
                    target_dropdown(&b, &mut d, w);
                    completer(ui, &te, &mut d);
                });
                ui.end_row();

                ui.label("Target Input:");
                // The choices follow the Target text, worked out when it changes.
                if d.inputs_for != d.target {
                    d.update_input_options(w);
                }
                editable_combo(
                    ui,
                    sid("io-input"),
                    &mut d.input,
                    &d.input_options.clone(),
                    field_w,
                    true,
                );
                ui.end_row();

                ui.label("Parameter:");
                ui.add(
                    egui::TextEdit::singleline(&mut d.param)
                        .hint_text("Optional parameter...")
                        .margin(vec2(8.0, 5.0))
                        .desired_width(field_w),
                );
                ui.end_row();

                ui.label("Delay:");
                ui.add(
                    egui::DragValue::new(&mut d.delay)
                        .range(0.0..=999.0)
                        .speed(0.1)
                        .fixed_decimals(2)
                        .suffix(" sec"),
                );
                ui.end_row();

                ui.label("");
                let (r, _) = ui.allocate_exact_size(vec2(field_w, 26.0), Sense::hover());
                crate::qt::check(
                    ui,
                    r,
                    sid("io-fire-once"),
                    &mut d.fire_once,
                    "Only fire once per play session",
                );
                ui.end_row();
            });
        ui.add_space(10.0);
        help(ui);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (cr, _) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::hover());
                if crate::qt::button(ui, cr, sid("io-cancel"), "Cancel", false).clicked() {
                    result = Some(false);
                }
                let (or, _) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::hover());
                if crate::qt::button(ui, or, sid("io-ok"), "OK", true).clicked() {
                    result = Some(true);
                }
            });
        });
    });
    if d.warning.is_none() && result.is_none() {
        let any_popup = modal.any_popup_open || completer_was_open;
        ctx.input_mut(|i| {
            if !any_popup && i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                result = Some(false);
            } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) && !any_popup {
                result = Some(true);
            }
        });
    }
    if let Some(msg) = d.warning {
        // `QMessageBox.warning(self, "Validation Error", msg)`.
        let mut ok = false;
        // Over the connection dialog: a child dialog.
        egui::Modal::new(sid("io-validation")).show_child_dialog(ctx, |ui| {
            ui.label(egui::RichText::new("Validation Error").strong());
            ui.add_space(6.0);
            ui.label(msg);
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::hover());
            ok = crate::qt::button(ui, r, sid("io-validation-ok"), "OK", true).clicked();
        });
        if ok
            || ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    || i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
            })
        {
            d.warning = None;
        }
        tab.dialog = Some(d);
        return None;
    }
    match result {
        None => {
            tab.dialog = Some(d);
            None
        }
        Some(false) => {
            ctx.memory_mut(|m| m.stop_text_input());
            None
        }
        Some(true) => {
            if let Some(msg) = d.invalid() {
                d.warning = Some(msg);
                tab.dialog = Some(d);
                return None;
            }
            ctx.memory_mut(|m| m.stop_text_input());
            let conn = d.connection(w);
            let typed = py_strip(&d.target).to_string();
            let mut list = tab.conns.clone();
            let label = match d.editing.filter(|&r| r < list.len()) {
                Some(r) => {
                    list[r] = conn;
                    "Edit Output"
                }
                None => {
                    list.push(conn);
                    "Add Output"
                }
            };
            tab.apply(label, list, d.name_target(&typed))
        }
    }
}

/// The dialog's grey help line, its terms in bold.
fn help(ui: &mut egui::Ui) {
    let f = crate::qt::font(ui);
    let fb = crate::qt::bold(ui);
    let mut job = egui::text::LayoutJob::default();
    let parts: [(&str, bool); 7] = [
        ("When ", false),
        ("My Output", true),
        (" fires, it will call ", false),
        ("Target Input", true),
        (" on the ", false),
        ("Target Entity", true),
        (
            " (its name or UUID). If a UUID is used the link survives renaming the target.",
            false,
        ),
    ];
    for (t, bold) in parts {
        job.append(
            t,
            0.0,
            egui::TextFormat {
                font_id: if bold { fb.clone() } else { f.clone() },
                color: HELP_TEXT,
                italics: true,
                ..Default::default()
            },
        );
    }
    job.wrap.max_width = ui.available_width().max(300.0);
    ui.label(job);
}

/// The ▼ button's menu (`_show_target_dropdown`).
fn target_dropdown(button: &egui::Response, d: &mut Dialog, w: &World) {
    let q = crate::qt::p();
    let mut chosen: Option<MenuLine> = None;
    egui::Popup::menu(button)
        .id(sid("io-target-menu"))
        .gap(2.0)
        .frame(
            egui::Frame::NONE
                .fill(q.popup)
                .stroke(Stroke::new(1.0, q.popup_border))
                .inner_margin(4.0),
        )
        .show(|ui| {
            ui.set_min_width(260.0);
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    for line in &d.menu {
                        match line {
                            MenuLine::Section(t) => {
                                ui.add_space(2.0);
                                ui.label(egui::RichText::new(*t).strong().color(q.dim));
                            }
                            MenuLine::Separator => {
                                ui.separator();
                            }
                            MenuLine::Entity { label, .. } => {
                                if ui.button(label).clicked() {
                                    chosen = Some(line.clone());
                                    ui.close();
                                }
                            }
                            MenuLine::Group { label, tip, .. } => {
                                if ui.button(label).on_hover_text(tip).clicked() {
                                    chosen = Some(line.clone());
                                    ui.close();
                                }
                            }
                            MenuLine::Empty => {
                                ui.add_enabled(
                                    false,
                                    egui::Button::new("No door/mover brushes or entities in world"),
                                );
                            }
                        }
                    }
                });
        });
    let picked = chosen.is_some();
    match chosen {
        Some(MenuLine::Entity { object, .. }) => d.pick_entity(w, object),
        Some(MenuLine::Group { name, id, .. }) => d.pick_group(w, &name, &id),
        _ => {}
    }
    if picked {
        // The choices are for this text now.
        d.inputs_for = d.target.clone();
        d.completer_open = false;
    }
}

/// The Target field's `QCompleter`: the names that start with what was
/// typed, under the field while it is being typed in. Up and Down walk
/// them, Enter takes the one they are on.
fn completer(ui: &mut egui::Ui, field: &egui::Response, d: &mut Dialog) {
    if !d.completer_open {
        return;
    }
    let over_list = d
        .completer_rect
        .is_some_and(|r| ui.rect_contains_pointer(r));
    let key = |k| ui.input(|i| i.key_pressed(k));
    if key(egui::Key::Enter) && d.completer_at.is_some_and(|i| i < d.matches.len()) {
        d.target = d.matches[d.completer_at.unwrap()].clone();
        d.completer_open = false;
        d.completer_rect = None;
        return;
    }
    if (!field.has_focus() && !over_list) || key(egui::Key::Escape) || key(egui::Key::Enter) {
        d.completer_open = false;
        d.completer_rect = None;
        return;
    }
    d.refresh_matches();
    if d.matches.is_empty() {
        d.completer_rect = None;
        return;
    }
    let (n, step) = (
        d.matches.len(),
        key(egui::Key::ArrowDown) as usize
            + (d.matches.len() - 1) * key(egui::Key::ArrowUp) as usize,
    );
    if step > 0 {
        d.completer_at = Some(
            d.completer_at
                .map_or(if step == 1 { 0 } else { n - 1 }, |i| (i + step) % n),
        );
    }
    let q = crate::qt::p();
    let width = field.rect.width();
    let mut picked = None;
    let shown = egui::Area::new(sid("io-target-completer"))
        .order(egui::Order::Tooltip)
        .fixed_pos(field.rect.left_bottom() + vec2(0.0, 2.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(q.popup)
                .stroke(Stroke::new(1.0, q.popup_border))
                .inner_margin(2.0)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for (i, m) in d.matches.iter().enumerate() {
                                let (row, rr) =
                                    ui.allocate_exact_size(vec2(width - 4.0, 22.0), Sense::click());
                                let on = d.completer_at == Some(i);
                                if on && step > 0 {
                                    rr.scroll_to_me(None);
                                }
                                if rr.hovered() || on {
                                    ui.painter().rect_filled(row, 0.0, q.select);
                                }
                                ui.painter().text(
                                    pos2(row.min.x + 6.0, row.center().y),
                                    Align2::LEFT_CENTER,
                                    m,
                                    crate::qt::font(ui),
                                    q.text,
                                );
                                if rr.clicked() {
                                    picked = Some(m.clone());
                                }
                            }
                        });
                });
        });
    d.completer_rect = Some(shown.response.rect);
    if let Some(m) = picked {
        d.target = m;
        d.completer_open = false;
        d.completer_rect = None;
    }
}

/// `QMessageBox.question(self, "Remove Connection", ...)`: Yes removes.
fn confirm_remove(ctx: &egui::Context, tab: &mut IoTab, row: usize) -> Option<IoEdit> {
    let Some(c) = tab.conns.get(row).map(|v| {
        OutputConnection::from_value(v).unwrap_or_else(|_| OutputConnection::new("", "", ""))
    }) else {
        tab.confirm = None;
        return None;
    };
    let mut answer = None;
    egui::Modal::new(sid("io-remove")).show_dialog(ctx, |ui| {
        ui.label(egui::RichText::new("Remove Connection").strong());
        ui.add_space(6.0);
        ui.label(format!(
            "Remove connection: {} -> {}.{}?",
            c.output_name, c.target_name, c.input_name
        ));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let (yr, _) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::hover());
            if crate::qt::button(ui, yr, sid("io-remove-yes"), "Yes", true).clicked() {
                answer = Some(true);
            }
            let (nr, _) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::hover());
            if crate::qt::button(ui, nr, sid("io-remove-no"), "No", false).clicked() {
                answer = Some(false);
            }
        });
    });
    if answer.is_none() {
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                answer = Some(false);
            } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                answer = Some(true);
            }
        });
    }
    match answer {
        Some(yes) => {
            tab.confirm = None;
            if yes {
                tab.remove_row(row)
            } else {
                None
            }
        }
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(doc: &str) -> World {
        World::from_level(&fio_json::parse(doc).unwrap()).unwrap()
    }

    const DOC: &str = r#"{"brushes": [
        {"id": "pad", "name": "pad", "pos": [0,0,0], "size": [64,64,64], "is_trigger": true,
         "io_connections": [
            {"output": "OnTrigger", "target": "old_lamp", "input": "Toggle", "parameter": "", "delay": 0.0, "fire_once": false, "target_id": "lamp-id"},
            {"output": "OnTrigger", "target": "ghost", "input": "Open", "parameter": "7", "delay": 1.5, "fire_once": true},
            {"output": "OnBogus", "target": "lamp", "input": "Opne", "parameter": "", "delay": 0.0, "fire_once": false, "target_id": "lamp-id"},
            {"output": "OnTrigger", "target": "crew", "input": "Show", "parameter": "", "delay": 0.0, "fire_once": false}]},
        {"id": "gate-id", "pos": [100,0,0], "size": [64,64,64], "is_door": true, "brush_group": "crew"}],
      "things": [
        {"type": "light", "pos": [0,0,0], "properties": {"type": "light", "name": "lamp", "id": "lamp-id"}, "io_connections": []},
        {"type": "light", "pos": [0,0,0], "properties": {"type": "light", "name": "", "id": "l2", "io_enabled": false, "brush_group": "crew"}, "io_connections": []}],
      "visgroups": [{"id": "vg-1", "name": "Lights", "ids": ["lamp-id", "l2"]}]}"#;

    fn pad(w: &World) -> ObjectRef {
        ObjectRef::Brush(w.brushes.handle(0))
    }

    /// Two lamps of one name, the wire to the second by its UUID: editing
    /// the delay keeps it there, and a renamed target shows its new name.
    #[test]
    fn an_edit_keeps_the_target_its_uuid_names() {
        let w = world(
            r#"{"brushes": [{"id": "pad", "name": "pad", "pos": [0,0,0], "size": [64,64,64], "is_trigger": true,
             "io_connections": [
                {"output": "OnTrigger", "target": "lamp", "input": "Toggle", "parameter": "", "delay": 0.0, "fire_once": false, "target_id": "second"},
                {"output": "OnTrigger", "target": "was", "input": "Show", "parameter": "", "delay": 0.0, "fire_once": false, "target_id": "third"}]}],
          "things": [
            {"type": "light", "pos": [0,0,0], "properties": {"type": "light", "name": "lamp", "id": "first"}, "io_connections": []},
            {"type": "light", "pos": [0,0,0], "properties": {"type": "light", "name": "lamp", "id": "second"}, "io_connections": []},
            {"type": "light", "pos": [0,0,0], "properties": {"type": "light", "name": "now", "id": "third"}, "io_connections": []}]}"#,
        );
        let tab = IoTab::build(&w, pad(&w));
        for (row, name, id) in [(0, "lamp", "second"), (1, "now", "third")] {
            let mut d = Dialog::open(&w, &tab, Some(row));
            assert_eq!(d.target, name);
            assert!(d.input_options.iter().any(|i| i == "TurnOn"));
            d.delay = 2.0;
            let c = d.connection(&w);
            assert_eq!(c.get("target").and_then(Value::as_str), Some(name));
            assert_eq!(c.get("target_id").and_then(Value::as_str), Some(id));
        }
        // Another name typed: the field decides.
        let mut d = Dialog::open(&w, &tab, Some(1));
        d.target = "lamp".into();
        d.update_input_options(&w);
        let c = d.connection(&w);
        assert_eq!(c.get("target_id").and_then(Value::as_str), Some("first"));
    }

    /// The text `MainWindow.validate_io_connections` shows for this map.
    #[test]
    fn the_whole_map_is_validated() {
        let mut w = world(DOC);
        assert_eq!(
            validation_report(&w),
            "3 of 4 connection(s) have problems:\n\n  \
             pad.OnTrigger targets 'ghost', which is not in this map\n  \
             pad.OnBogus calls 'Opne', which light entities do not accept\n  \
             pad.OnBogus fires 'OnBogus', which trigger entities do not have"
        );
        w = World::new();
        assert_eq!(validation_report(&w), "0 of 0 connection(s) have problems.");
    }

    /// What Validate All Connections says of every shipped map is Python's
    /// report, word for word (`diff/python/emit_io_registry_fixtures.py`;
    /// a map without problems says so in our own words). No shipped map
    /// has a problem; `io_identity` has six.
    #[test]
    fn every_map_validates_as_in_python() {
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let read = |p: &str| {
            fio_json::parse_bytes(&fio_format::pack_maps::read(&root.join(p)).unwrap()).unwrap()
        };
        let fixture = read("tests/diff/fixtures/io_registry.json");
        let maps = fixture.get("maps").unwrap().as_object().unwrap();
        for (path, said) in maps.iter() {
            let shipped = fio_app::mapview::load_doc(&read(path)).unwrap();
            // (A map changed since the recording is kept as it was; what is
            // shipped has no problem either.)
            let kept = fio_diff::map_file(&root.join(&**path));
            let w = if kept == root.join(&**path) {
                shipped
            } else {
                assert!(validation_report(&shipped).starts_with("0 of "), "{path}");
                fio_app::mapview::load_doc(&read(kept.to_str().unwrap())).unwrap()
            };
            let said = said.as_str().unwrap();
            let said = match said.strip_suffix(":\n\n") {
                Some(clean) => format!("{clean}."),
                None => said.to_string(),
            };
            // An unknown entity's own wires count here (its plugin is
            // missing); Python keeps them out of sight.
            let said = said.replace("5 of 21", "6 of 22").replace(
                "\n  Odd. fires",
                "\n  Later.OnZap targets '<unnamed>', which is not in this map\n  Odd. fires",
            );
            assert_eq!(validation_report(&w), said, "{path}");
            // The window (`map_reports`) finds as many.
            let window = fio_app::map_reports::validate(&w);
            let count = format!(
                "{} of {} connection(s)",
                window.problems.len(),
                window.total
            );
            assert!(said.starts_with(&count), "{path}: {count}");
        }
    }

    #[test]
    fn rows_resolve_by_uuid_and_flag_mistakes() {
        let w = world(DOC);
        let tab = IoTab::build(&w, pad(&w));
        assert_eq!(tab.rows.len(), 4);
        // By its UUID: the target's current name, and where it came from.
        let r = &tab.rows[0];
        assert_eq!(r[1].text, "lamp");
        assert_eq!(r[1].tip.as_deref(), Some("Resolved by ID (was 'old_lamp')"));
        assert_eq!(r[3].text, "-");
        assert_eq!(r[4].text, "-");
        // Not in the map: red, and said so.
        let r = &tab.rows[1];
        assert_eq!(r[1].colour, Some(MISSING));
        assert_eq!(r[1].tip.as_deref(), Some("Target entity not found!"));
        assert_eq!(r[3].text, "7");
        assert_eq!(r[4].text, "1.50s (once)");
        // An input the light does not take, an output the trigger has not.
        let r = &tab.rows[2];
        assert_eq!(r[2].colour, Some(UNKNOWN));
        assert_eq!(
            r[2].tip.as_deref(),
            Some("calls 'Opne', which light entities do not accept")
        );
        assert_eq!(r[0].colour, Some(UNKNOWN));
        assert_eq!(
            r[0].tip.as_deref(),
            Some("fires 'OnBogus', which trigger entities do not have")
        );
        // A brush group.
        let r = &tab.rows[3];
        assert_eq!(r[1].text, "crew");
        assert_eq!(
            r[1].tip.as_deref(),
            Some("Group: 2 member(s) receive this input; members without it ignore it")
        );
        assert_eq!(tab.enabled, None, "a brush has no I/O Enabled box");
        assert_eq!(tab.outputs, registry().get_output_names("trigger"));
        assert_eq!(tab.inputs, registry().get_input_names("trigger"));
    }

    #[test]
    fn an_entity_reads_its_io_enabled() {
        let w = world(DOC);
        let tab = IoTab::build(&w, ObjectRef::Thing(w.things.handle(1)));
        assert_eq!(tab.enabled, Some(false));
        let tab = IoTab::build(&w, ObjectRef::Thing(w.things.handle(0)));
        assert_eq!(tab.enabled, Some(true));
        assert_eq!(tab.inputs, registry().get_input_names("light"));
    }

    #[test]
    fn the_dialog_stores_the_uuid_of_what_it_names() {
        let w = world(DOC);
        let tab = IoTab::build(&w, pad(&w));
        let mut d = Dialog::open(&w, &tab, None);
        assert_eq!(d.output, tab.outputs[0], "the first output is shown");
        // By name.
        d.target = "lamp".into();
        d.update_input_options(&w);
        assert_eq!(d.input_options, registry().get_input_names("light"));
        assert_eq!(d.input, d.input_options[0], "the first input is shown");
        let c = d.connection(&w);
        assert_eq!(c.get("target"), Some(&Value::Str("lamp".into())));
        assert_eq!(c.get("target_id"), Some(&Value::Str("lamp-id".into())));
        // A pasted UUID: the entity's real name shown.
        d.target = "lamp-id".into();
        let c = d.connection(&w);
        assert_eq!(c.get("target"), Some(&Value::Str("lamp".into())));
        assert_eq!(c.get("target_id"), Some(&Value::Str("lamp-id".into())));
        // A visgroup by name: its UUID is stored.
        d.target = "Lights".into();
        d.update_input_options(&w);
        assert_eq!(d.input_options, registry().get_input_names("light"));
        let c = d.connection(&w);
        assert_eq!(c.get("target_id"), Some(&Value::Str("vg-1".into())));
        // Nothing by that name: name only.
        d.target = "nobody".into();
        d.update_input_options(&w);
        assert!(d.input_options.is_empty());
        assert_eq!(d.input, "");
        let c = d.connection(&w);
        assert_eq!(c.get("target_id"), None);
    }

    #[test]
    fn editing_keeps_an_unresolved_targets_id_and_rounds_the_delay() {
        let doc = DOC.replace(
            r#""delay": 1.5"#,
            r#""delay": 1.257, "target_id": "gone-id""#,
        );
        let w = world(&doc);
        let tab = IoTab::build(&w, pad(&w));
        let d = Dialog::open(&w, &tab, Some(1));
        assert_eq!(d.target, "ghost");
        assert_eq!(
            d.input, "Open",
            "the connection's input, not the first choice"
        );
        assert_eq!(d.delay, 1.26);
        let c = d.connection(&w);
        assert_eq!(c.get("target_id"), Some(&Value::Str("gone-id".into())));
        assert_eq!(c.get("delay"), Some(&Value::Float(1.26)));
        assert_eq!(c.get("fire_once"), Some(&Value::Bool(true)));
    }

    #[test]
    fn an_unnamed_pick_is_named_with_the_edit() {
        let w = world(DOC);
        let tab = IoTab::build(&w, pad(&w));
        let mut d = Dialog::open(&w, &tab, None);
        let gate = ObjectRef::Brush(w.brushes.handle(1));
        d.pick_entity(&w, gate);
        let name = d.target.clone();
        let parts: Vec<&str> = name.split('_').collect();
        assert_eq!(parts.len(), 3, "{name}");
        assert!(ADJECTIVES.contains(&parts[0]) && NOUNS.contains(&parts[1]));
        assert!((1..=999).contains(&parts[2].parse::<u32>().unwrap()));
        assert_eq!(d.input_options, registry().get_input_names("door"));
        let c = d.connection(&w);
        assert_eq!(c.get("target_id"), Some(&Value::Str("gate-id".into())));
        assert_eq!(d.name_target(&name), Some((gate, name.clone())));
        // Typed away from it: no longer the pick.
        d.target = "lamp".into();
        d.update_input_options(&w);
        assert_eq!(d.name_target("lamp"), None);
    }

    #[test]
    fn validation_and_the_drop_down() {
        let w = world(DOC);
        let tab = IoTab::build(&w, pad(&w));
        let mut d = Dialog::open(&w, &tab, None);
        d.output = " ".into();
        assert_eq!(d.invalid(), Some("Please select an output."));
        d.output = "OnTrigger".into();
        assert_eq!(d.invalid(), Some("Please enter a target entity name."));
        d.target = "lamp".into();
        d.input = String::new();
        assert_eq!(d.invalid(), Some("Please select a target input."));
        d.input = "Toggle".into();
        assert_eq!(d.invalid(), None);
        let labels: Vec<String> = d
            .menu
            .iter()
            .map(|l| match l {
                MenuLine::Section(s) => format!("# {s}"),
                MenuLine::Separator => "--".into(),
                MenuLine::Entity { label, .. } | MenuLine::Group { label, .. } => label.clone(),
                MenuLine::Empty => "empty".into(),
            })
            .collect();
        assert_eq!(
            labels,
            [
                "# DOOR / MOVER BRUSHES",
                "<unnamed door>  [door]",
                "--",
                "# ENTITIES (THINGS)",
                "<unnamed light>  [light]",
                "lamp  [light]",
                "--",
                "# GROUPS",
                "crew  [group: 2]",
                "Lights  [group: 2]",
            ]
        );
        assert_eq!(d.names, ["pad", "lamp", "Lights", "crew"]);
    }

    /// A trigger is wired to a section as to a door: it is in the list, by
    /// its name, with the inputs that switch it.
    #[test]
    fn a_section_can_be_wired_to() {
        let doc = DOC.replace(
            r#"{"id": "gate-id","#,
            r#"{"id": "sec-id", "name": "Basement", "pos": [0,0,0], "size": [512,512,512], "is_section": true}, {"id": "gate-id","#,
        );
        let w = world(&doc);
        let tab = IoTab::build(&w, pad(&w));
        let mut d = Dialog::open(&w, &tab, None);
        let section = ObjectRef::Brush(w.brushes.handle(1));
        let listed = d.menu.iter().any(|l| {
            matches!(l, MenuLine::Entity { label, object }
                if label == "Basement  [section]" && *object == section)
        });
        assert!(listed);
        d.pick_entity(&w, section);
        for input in ["TurnOff", "TurnOn", "Toggle"] {
            assert!(d.input_options.iter().any(|i| i == input), "{input}");
        }
        let c = d.connection(&w);
        assert_eq!(c.get("target"), Some(&Value::Str("Basement".into())));
        assert_eq!(c.get("target_id"), Some(&Value::Str("sec-id".into())));
        assert_eq!(
            IoTab::build(&w, section).outputs,
            registry().get_output_names("section")
        );
    }

    #[test]
    fn copy_and_remove_lists() {
        let w = world(DOC);
        let tab = IoTab::build(&w, pad(&w));
        let Some(IoEdit::Apply(Command::EditConnections {
            connections, label, ..
        })) = tab.copy_row(1)
        else {
            panic!()
        };
        assert_eq!(label, "Copy Output");
        assert_eq!(connections.len(), 5);
        assert_eq!(connections[4], tab.conns[1]);
        let Some(IoEdit::Apply(Command::EditConnections { connections, .. })) = tab.remove_row(0)
        else {
            panic!()
        };
        assert_eq!(connections, tab.conns[1..].to_vec());
    }
}
