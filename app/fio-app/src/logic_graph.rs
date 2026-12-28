//! The Logic Graph's model (`editor/logic_graph_widget.py`): a node for
//! every named brush and entity, a wire for every I/O connection between
//! them, where the nodes stand, and what Apply writes back to the map.
//! Window-free; `logic_graph_ui.rs` draws it.
//!
//! A node is its entity's UUID, so undo, redo and a rename never move a
//! wire to another entity. A connection the graph cannot draw (its target
//! is not in the map, or an input or output its type does not declare) is
//! remembered and written back untouched by Apply; one it draws keeps its
//! map record as it is until it is edited here.

use fio_json::{Map, Value};
use fio_logic::connection::OutputConnection;
use fio_logic::manager::{entity_type_for_io, EntityKind};
use fio_logic::pystr::py_str;
use fio_logic::registry::IoRegistry;
use fio_sim::gui;
use fio_world::{ObjectRef, World};
use std::collections::{BTreeMap, HashMap};

/// The map's own key for the nodes' places: `{"node_positions": {id: {x, y}}}`.
pub const LEVEL_KEY: &str = "logic_graph";

/// Between the longest input name and the longest output name of a row.
pub const COLUMN_GAP: f64 = 24.0;

/// A node's sizes, from the interface font (`_node_metrics`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub pin_r: f64,
    /// The least width.
    pub nw: f64,
    pub nh_hdr: f64,
    pub nh_pin: f64,
    pub nh_pad: f64,
}

impl Metrics {
    /// From the font's line height and average character width.
    pub fn of_font(height: f64, average: f64) -> Metrics {
        Metrics {
            pin_r: (height / 3.0).floor().max(5.0),
            nw: (average * 24.0).max(200.0),
            nh_hdr: height + 16.0,
            nh_pin: height + 10.0,
            nh_pad: 10.0,
        }
    }
}

/// The three fonts a node is written in: its name (bold), its pins (one
/// point smaller) and its type and notices (two smaller).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Name,
    Pin,
    Small,
}

/// A text's width in a face, at the graph's own scale.
pub type Measure<'a> = dyn Fn(Face, &str) -> f64 + 'a;

/// Python's `IO_REGISTRY` built once.
pub fn registry() -> &'static IoRegistry {
    static REG: std::sync::OnceLock<IoRegistry> = std::sync::OnceLock::new();
    REG.get_or_init(IoRegistry::with_defaults)
}

#[derive(Clone, Debug)]
pub struct Node {
    /// The entity's UUID ("" for one that has none).
    pub id: String,
    pub object: ObjectRef,
    pub name: String,
    pub kind: String,
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub show_all: bool,
    /// Every input shown while a wire is being dragged.
    pub revealed: bool,
    /// The outputs and inputs shown, top to bottom.
    pub rows_out: Vec<String>,
    pub rows_in: Vec<String>,
}

impl Node {
    pub fn hidden_out(&self) -> usize {
        self.outputs.len() - self.rows_out.len()
    }
    pub fn hidden_in(&self) -> usize {
        self.inputs.len() - self.rows_in.len()
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }

    /// Where a wire meets a pin; a pin not shown is met at the header.
    pub fn pin(&self, m: &Metrics, output: bool, name: &str) -> (f64, f64) {
        let rows = if output {
            &self.rows_out
        } else {
            &self.rows_in
        };
        let x = self.x + if output { self.w } else { 0.0 };
        let y = match rows.iter().position(|r| r == name) {
            Some(r) => m.nh_hdr + r as f64 * m.nh_pin + (m.nh_pin / 2.0).floor(),
            None => m.nh_hdr * 0.5,
        };
        (x, self.y + y)
    }

    /// `_fit_width`: its longest input and output side by side, and its
    /// header. From every declared pin, so expanding never changes it.
    fn fit_width(&self, m: &Metrics, measure: &Measure) -> f64 {
        let widest = |names: &[String]| {
            names
                .iter()
                .map(|n| measure(Face::Pin, n))
                .fold(0.0, f64::max)
        };
        let (i, o) = (widest(&self.inputs), widest(&self.outputs));
        let margin = m.pin_r * 2.0 + 6.0;
        let rows = 2.0 * margin + i + o + if i > 0.0 && o > 0.0 { COLUMN_GAP } else { 0.0 };
        let header =
            10.0 + measure(Face::Name, &self.name) + 16.0 + measure(Face::Small, &self.kind) + 8.0;
        (m.nw.max(rows + 6.0).max(header + 6.0) / 10.0).ceil() * 10.0
    }
}

/// One drawn connection.
#[derive(Clone, Debug)]
pub struct Wire {
    /// Its source node's index, and its target's.
    pub src: usize,
    pub output: String,
    pub dst: usize,
    pub input: String,
    /// The connection as its source's record holds it.
    pub record: Value,
}

impl Wire {
    pub fn connection(&self) -> OutputConnection {
        OutputConnection::from_value(&self.record)
            .unwrap_or_else(|_| OutputConnection::new("", "", ""))
    }

    /// What it carries: `"param  ·  0.5s  ·  once"`.
    pub fn label(&self) -> String {
        let c = self.connection();
        let mut parts = Vec::new();
        if !c.parameter.is_empty() {
            parts.push(c.parameter.clone());
        }
        if c.delay > 0.0 {
            parts.push(format!("{}s", fio_sim::sky_cycle::py_g(c.delay)));
        }
        if c.fire_once {
            parts.push("once".into());
        }
        parts.join("  \u{b7}  ")
    }

    /// Whether it finds its target by name alone (a rename breaks it).
    pub fn by_name(&self) -> bool {
        self.connection().target_id.is_empty()
    }
}

/// The connections of one entity that have no wire.
#[derive(Clone, Debug)]
struct Kept {
    id: String,
    object: ObjectRef,
    records: Vec<Value>,
}

/// What Apply writes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Applied {
    /// Each entity whose connections change, with its new list.
    pub writes: Vec<(ObjectRef, Vec<Value>)>,
    /// The wires written, changed or not.
    pub count: usize,
    /// Entities the graph shows that are no longer in the map.
    pub skipped: usize,
    /// Nothing the graph shows is in the map any more.
    pub gone: bool,
}

#[derive(Clone, Debug)]
pub struct Graph {
    pub metrics: Metrics,
    pub nodes: Vec<Node>,
    pub wires: Vec<Wire>,
    kept: Vec<Kept>,
    /// The places the user (or an Apply or Arrange) gave: by id. A node
    /// without one is laid out by the graph.
    saved: BTreeMap<String, (f64, f64)>,
}

fn props_of(w: &World, o: ObjectRef) -> Option<&Map> {
    match o {
        ObjectRef::Brush(h) => w.brushes.record(h),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| &w.things.props[r]),
    }
}

/// A text property, `""` for a falsy value.
pub fn text_of(p: &Map, key: &str) -> String {
    match p.get(key) {
        Some(Value::Str(s)) => s.clone(),
        Some(v) if v.truthy() => py_str(v),
        _ => String::new(),
    }
}

/// `_entity_name(entity)`.
pub fn name_of(w: &World, o: ObjectRef) -> String {
    props_of(w, o)
        .map(|p| text_of(p, "name"))
        .unwrap_or_default()
}

/// The screens an entity shows a GUI on (`gui_surface.gui_faces`). A Prop's
/// are all the layouts it carries: whether its model still has each screen
/// is not looked up.
fn gui_layouts(w: &World, o: ObjectRef) -> Vec<&Map> {
    let Some(p) = props_of(w, o) else {
        return Vec::new();
    };
    match o {
        ObjectRef::Brush(_) => gui::brush_gui_faces(p)
            .iter()
            .filter_map(|k| gui::layout_for(p, k))
            .collect(),
        ObjectRef::Thing(_) => gui::layouts(p)
            .into_iter()
            .flat_map(|l| l.iter())
            .filter_map(|(_, l)| l.as_object())
            .collect(),
    }
}

/// `names`, then those of `own` it has not (`entity_inputs`).
fn with_own(mut names: Vec<String>, own: Vec<String>) -> Vec<String> {
    let seen: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    names.extend(
        own.into_iter()
            .filter(|n| !seen.contains(&n.to_lowercase())),
    );
    names
}

/// The inputs and outputs a GUI gives an object, beyond its type's
/// (`_gui_entity_io`); and a Player Start's outputs, one for each of its
/// Game keys, a LogicDice's, one for each total;
/// and a LogicSwap's, one for each look.
pub fn gui_io(w: &World, o: ObjectRef) -> (Vec<String>, Vec<String>) {
    let keys = props_of(w, o)
        .map(fio_sim::game_keys::outputs_of)
        .unwrap_or_default();
    if !keys.is_empty() {
        return (Vec::new(), keys);
    }
    let totals = props_of(w, o)
        .map(fio_logic::dice::outputs_of)
        .unwrap_or_default();
    if !totals.is_empty() {
        return (Vec::new(), totals);
    }
    let looks = props_of(w, o)
        .map(fio_logic::swap::outputs_of)
        .unwrap_or_default();
    if !looks.is_empty() {
        return (Vec::new(), looks);
    }
    let faces = gui_layouts(w, o);
    if faces.is_empty() {
        return Default::default();
    }
    (
        gui::GUI_INPUTS.iter().map(|i| i.0.to_string()).collect(),
        gui::outputs_of(&faces),
    )
}

/// `entity_input_names(entity)`: its type's, then its GUI's.
pub fn input_names(w: &World, o: ObjectRef) -> Vec<String> {
    with_own(
        registry().get_input_names(&io_type_of(w, o)),
        gui_io(w, o).0,
    )
}

/// `entity_output_names(entity)`: its type's, then its GUI's buttons' and
/// lists'.
pub fn output_names(w: &World, o: ObjectRef) -> Vec<String> {
    with_own(
        registry().get_output_names(&io_type_of(w, o)),
        gui_io(w, o).1,
    )
}

/// The entity's UUID.
pub fn id_of(w: &World, o: ObjectRef) -> String {
    props_of(w, o).map(|p| text_of(p, "id")).unwrap_or_default()
}

/// `get_entity_type_for_io(entity)`.
pub fn io_type_of(w: &World, o: ObjectRef) -> String {
    let Some(p) = props_of(w, o) else {
        return "unknown".into();
    };
    match o {
        ObjectRef::Brush(_) => record_io_type(p),
        ObjectRef::Thing(_) => entity_type_for_io(Some(EntityKind::Thing), Some(p), None),
    }
}

/// [`io_type_of`] a brush's record.
pub fn record_io_type(rec: &Map) -> String {
    entity_type_for_io(
        Some(EntityKind::Brush),
        Some(rec),
        fio_geometry::kinds::solid_tool_kind(rec),
    )
}

/// The entity's connections, as its record holds them.
pub fn connections_of(w: &World, o: ObjectRef) -> Vec<Value> {
    match o {
        ObjectRef::Thing(h) => w
            .things
            .row(h)
            .map(|r| w.things.io[r].clone())
            .unwrap_or_default(),
        ObjectRef::Brush(h) => w
            .brushes
            .record(h)
            .and_then(|r| r.get("io_connections").or_else(|| r.get("_io_connections")))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    }
}

/// Every object, the entities first (the graph's order).
fn objects(w: &World) -> impl Iterator<Item = ObjectRef> + '_ {
    (0..w.things.len())
        .map(|r| ObjectRef::Thing(w.things.handle(r)))
        .chain((0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r))))
}

/// The nodes' places the map holds.
pub fn saved_positions(w: &World) -> BTreeMap<String, (f64, f64)> {
    let mut out = BTreeMap::new();
    let map = w
        .level_value(LEVEL_KEY)
        .and_then(|v| v.get("node_positions"))
        .and_then(Value::as_object);
    for (id, p) in map.into_iter().flat_map(Map::iter) {
        if let (Some(x), Some(y)) = (
            p.get("x").and_then(Value::as_f64),
            p.get("y").and_then(Value::as_f64),
        ) {
            if x.is_finite() && y.is_finite() {
                out.insert(id.as_str().to_string(), (x, y));
            }
        }
    }
    out
}

/// The map's value for these places.
pub fn positions_value(places: impl Iterator<Item = (String, (f64, f64))>) -> Value {
    let mut all = Map::new();
    for (id, (x, y)) in places {
        let mut p = Map::with_capacity(2);
        p.insert("x", Value::Float(x));
        p.insert("y", Value::Float(y));
        all.insert(id.as_str(), Value::Object(p));
    }
    let mut out = Map::with_capacity(1);
    out.insert("node_positions", Value::Object(all));
    Value::Object(out)
}

/// What the graph is made of, as a number: every named object's id, name,
/// type and connections. An edit that leaves it alone (a moved brush, a
/// changed light) leaves the graph as it is.
pub fn signature(w: &World) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for o in objects(w) {
        let Some(p) = props_of(w, o) else { continue };
        let name = text_of(p, "name");
        let conns = match o {
            ObjectRef::Thing(t) => w.things.row(t).map(|r| w.things.io[r].as_slice()),
            ObjectRef::Brush(_) => p
                .get("io_connections")
                .and_then(Value::as_array)
                .map(Vec::as_slice),
        }
        .unwrap_or(&[]);
        if name.is_empty() && conns.is_empty() {
            continue;
        }
        name.hash(&mut h);
        text_of(p, "id").hash(&mut h);
        io_type_of(w, o).hash(&mut h);
        for c in conns {
            fio_json::dumps_compact(c).hash(&mut h);
        }
        0xffu8.hash(&mut h);
    }
    h.finish()
}

impl Graph {
    /// The map's graph (`LogicGraphScene.__init__`).
    pub fn build(w: &World, metrics: Metrics, measure: &Measure) -> Graph {
        let mut g = Graph {
            metrics,
            nodes: Vec::new(),
            wires: Vec::new(),
            kept: Vec::new(),
            saved: saved_positions(w),
        };
        for o in objects(w) {
            g.push_node(w, o, measure);
        }
        g.build_wires(w);
        g.relayout_each(&(0..g.nodes.len()).collect::<Vec<_>>());
        g.reflow();
        g
    }

    fn push_node(&mut self, w: &World, o: ObjectRef, measure: &Measure) -> Option<usize> {
        let name = name_of(w, o);
        if name.is_empty() || (name == "?" && matches!(o, ObjectRef::Thing(_))) {
            return None;
        }
        let kind = io_type_of(w, o);
        let mut n = Node {
            id: id_of(w, o),
            object: o,
            outputs: output_names(w, o),
            inputs: input_names(w, o),
            name,
            kind,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            show_all: false,
            revealed: false,
            rows_out: Vec::new(),
            rows_in: Vec::new(),
        };
        n.w = n.fit_width(&self.metrics, measure);
        if let Some(&(x, y)) = self.saved.get(&n.id) {
            (n.x, n.y) = (x, y);
        }
        self.nodes.push(n);
        Some(self.nodes.len() - 1)
    }

    /// Nodes for objects added since (the wizard's), under the graph's
    /// lowest node. Those that have one already are left alone.
    pub fn add_nodes(&mut self, w: &World, objects: &[ObjectRef], measure: &Measure) {
        let mut y = self
            .nodes
            .iter()
            .map(|n| n.y + n.h + 40.0)
            .fold(0.0, f64::max);
        let x = self.nodes.iter().map(|n| n.x).fold(f64::INFINITY, f64::min);
        for &o in objects {
            if self.nodes.iter().any(|n| n.object == o) {
                continue;
            }
            if let Some(i) = self.push_node(w, o, measure) {
                self.relayout(i);
                let n = &mut self.nodes[i];
                (n.x, n.y) = (if x.is_finite() { x } else { 0.0 }, y);
                y += n.h + 40.0;
                let place = (n.x, n.y);
                self.saved.insert(n.id.clone(), place);
            }
        }
    }

    /// The graph made again after a change to the map: nodes `old` had stay
    /// as they were there (their places, their pins opened), and the others
    /// go below them.
    pub fn keep_layout(&mut self, old: &Graph) {
        let was: HashMap<&str, &Node> = old.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let mut below = old
            .nodes
            .iter()
            .map(|n| n.y + n.h + 40.0)
            .fold(f64::NEG_INFINITY, f64::max);
        let left = old.nodes.iter().map(|n| n.x).fold(f64::INFINITY, f64::min);
        if old.nodes.is_empty() {
            return;
        }
        for i in 0..self.nodes.len() {
            match was.get(self.nodes[i].id.as_str()) {
                Some(o) => {
                    (self.nodes[i].x, self.nodes[i].y) = (o.x, o.y);
                    if self.nodes[i].show_all != o.show_all {
                        self.nodes[i].show_all = o.show_all;
                        self.relayout(i);
                    }
                }
                None => {
                    (self.nodes[i].x, self.nodes[i].y) = (left, below);
                    below += self.nodes[i].h + 40.0;
                }
            }
        }
        self.place_all();
    }

    /// `_build_connections`: a wire for each connection that can be drawn,
    /// the target found by its UUID, then by name (the first of that name).
    fn build_wires(&mut self, w: &World) {
        let mut by_name: HashMap<&str, usize> = HashMap::new();
        let mut by_id: HashMap<&str, usize> = HashMap::new();
        let mut by_object: HashMap<ObjectRef, usize> = HashMap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            by_name.entry(&n.name).or_insert(i);
            if !n.id.is_empty() {
                by_id.insert(&n.id, i);
            }
            by_object.insert(n.object, i);
        }
        let mut wires = Vec::new();
        let mut kept: Vec<Kept> = Vec::new();
        for o in objects(w) {
            let src = by_object.get(&o).copied();
            let mut left = Vec::new();
            for record in connections_of(w, o) {
                let wire = src
                    .zip(OutputConnection::from_value(&record).ok())
                    .and_then(|(src, c)| {
                        let dst = by_id
                            .get(c.target_id.as_str())
                            .filter(|_| !c.target_id.is_empty())
                            .or_else(|| by_name.get(c.target_name.as_str()))
                            .copied()?;
                        let drawn = self.nodes[src].outputs.contains(&c.output_name)
                            && self.nodes[dst].inputs.contains(&c.input_name);
                        drawn.then_some((src, dst, c))
                    });
                match wire {
                    Some((src, dst, c)) => wires.push(Wire {
                        src,
                        output: c.output_name,
                        dst,
                        input: c.input_name,
                        record,
                    }),
                    None => left.push(record),
                }
            }
            if !left.is_empty() {
                kept.push(Kept {
                    id: id_of(w, o),
                    object: o,
                    records: left,
                });
            }
        }
        self.wires = wires;
        self.kept = kept;
    }

    /// Which of a node's pins are shown, and its height: those with a wire,
    /// or all of them.
    pub fn relayout(&mut self, i: usize) {
        self.relayout_each(&[i]);
    }

    fn relayout_each(&mut self, which: &[usize]) {
        // The pins in use, by node: found once however many nodes there are.
        let mut used: HashMap<usize, (Vec<&str>, Vec<&str>)> =
            which.iter().map(|&i| (i, Default::default())).collect();
        for w in &self.wires {
            if let Some(u) = used.get_mut(&w.src) {
                u.0.push(&w.output);
            }
            if let Some(u) = used.get_mut(&w.dst) {
                u.1.push(&w.input);
            }
        }
        let m = self.metrics;
        for (i, (outs, ins)) in used {
            let n = &mut self.nodes[i];
            let all = n.show_all || n.revealed;
            let shown = |names: &[String], used: &[&str]| -> Vec<String> {
                names
                    .iter()
                    .filter(|p| all || used.contains(&p.as_str()))
                    .cloned()
                    .collect()
            };
            n.rows_out = shown(&n.outputs, &outs);
            n.rows_in = shown(&n.inputs, &ins);
            let mut rows = n.rows_out.len().max(n.rows_in.len()).max(1);
            if n.hidden_out() + n.hidden_in() > 0 {
                rows += 1;
            }
            n.h = m.nh_hdr + rows as f64 * m.nh_pin + m.nh_pad;
        }
    }

    /// `reflow_auto_placed`: the nodes nobody has placed, packed into
    /// columns by their heights.
    pub fn reflow(&mut self) {
        let auto: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| !self.saved.contains_key(&self.nodes[i].id))
            .collect();
        if auto.is_empty() {
            return;
        }
        let spacing = auto.iter().map(|&i| self.nodes[i].w).fold(0.0, f64::max) + 60.0;
        let per_column = ((auto.len() as f64).sqrt() as usize).max(1);
        let mut y = 0.0;
        for (k, &i) in auto.iter().enumerate() {
            if k % per_column == 0 {
                y = 0.0;
            }
            let n = &mut self.nodes[i];
            n.x = (k / per_column) as f64 * spacing;
            n.y = y;
            y += n.h + 40.0;
        }
    }

    pub fn set_show_all(&mut self, i: usize, show: bool) {
        if self.nodes[i].show_all != show {
            self.nodes[i].show_all = show;
            self.relayout(i);
            self.reflow();
        }
    }

    pub fn set_all_expanded(&mut self, show: bool) {
        let which: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].show_all != show)
            .collect();
        for &i in &which {
            self.nodes[i].show_all = show;
        }
        self.relayout_each(&which);
        self.reflow();
    }

    /// Every other node's pins shown (or as they were), while a wire is
    /// dragged from node `src`.
    pub fn reveal_targets(&mut self, src: usize, show: bool) {
        let which: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| i != src && self.nodes[i].revealed != show)
            .collect();
        for &i in &which {
            self.nodes[i].revealed = show;
        }
        self.relayout_each(&which);
    }

    /// `find_nodes`: those whose name or type holds `text`, in any case.
    pub fn find(&self, text: &str) -> Vec<usize> {
        let needle = text.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        (0..self.nodes.len())
            .filter(|&i| {
                let n = &self.nodes[i];
                n.name.to_lowercase().contains(&needle) || n.kind.to_lowercase().contains(&needle)
            })
            .collect()
    }

    /// `auto_arrange`: a node's column is the longest chain of connections
    /// that reaches it (so many steps at most: logic may loop).
    pub fn arrange(&mut self) {
        let count = self.nodes.len();
        if count == 0 {
            return;
        }
        let mut down: Vec<Vec<usize>> = vec![Vec::new(); count];
        let mut indegree = vec![0usize; count];
        for w in self.wires.iter().filter(|w| w.src != w.dst) {
            down[w.src].push(w.dst);
            indegree[w.dst] += 1;
        }
        let mut column = vec![0usize; count];
        let mut frontier: Vec<usize> = (0..count).filter(|&i| indegree[i] == 0).collect();
        if frontier.is_empty() {
            frontier = (0..count).collect();
        }
        let mut depth = 0;
        while !frontier.is_empty() && depth < count + 1 {
            let mut next = Vec::new();
            for &n in &frontier {
                for &t in &down[n] {
                    if column[t] < column[n] + 1 {
                        column[t] = column[n] + 1;
                        next.push(t);
                    }
                }
            }
            frontier = next;
            depth += 1;
        }
        let mut columns: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, &c) in column.iter().enumerate() {
            columns.entry(c).or_default().push(i);
        }
        let mut x = 0.0;
        for mut col in columns.into_values() {
            col.sort_by_key(|&i| self.nodes[i].name.to_lowercase());
            let mut y = 0.0;
            for &i in &col {
                let n = &mut self.nodes[i];
                (n.x, n.y) = (x, y);
                y += n.h + 40.0;
            }
            x += col.iter().map(|&i| self.nodes[i].w).fold(0.0, f64::max) + 90.0;
        }
        self.place_all();
    }

    /// Every node's place is now a decision (`store_positions`).
    pub fn place_all(&mut self) {
        self.saved = self
            .nodes
            .iter()
            .filter(|n| !n.id.is_empty())
            .map(|n| (n.id.clone(), (n.x, n.y)))
            .collect();
    }

    /// Node `i` was put where it is by hand.
    pub fn place(&mut self, i: usize) {
        let n = &self.nodes[i];
        if !n.id.is_empty() {
            self.saved.insert(n.id.clone(), (n.x, n.y));
        }
    }

    /// The map's value for the places decided so far; `None` with none.
    pub fn level_value(&self) -> Option<Value> {
        // The nodes' own order, as Python writes them.
        let placed = |n: &Node| self.saved.get(&n.id).map(|&p| (n.id.clone(), p));
        (!self.saved.is_empty()).then(|| positions_value(self.nodes.iter().filter_map(placed)))
    }

    /// `_create_connection`; whether it made one (a second wire between the
    /// same two pins is not made).
    #[allow(clippy::too_many_arguments)]
    pub fn connect(
        &mut self,
        src: usize,
        output: &str,
        dst: usize,
        input: &str,
        parameter: &str,
        delay: f64,
        once: bool,
    ) -> bool {
        if !self.nodes[src].outputs.iter().any(|o| o == output)
            || !self.nodes[dst].inputs.iter().any(|i| i == input)
            || self
                .wires
                .iter()
                .any(|w| w.src == src && w.dst == dst && w.output == output && w.input == input)
        {
            return false;
        }
        let c = OutputConnection::new(output, &self.nodes[dst].name, input)
            .with_parameter(parameter)
            .with_delay(delay)
            .with_fire_once(once)
            .with_target_id(&self.nodes[dst].id);
        let record = Value::Object(c.to_dict());
        self.wires.push(Wire {
            src,
            output: output.into(),
            dst,
            input: input.into(),
            record,
        });
        self.relayout(src);
        self.relayout(dst);
        true
    }

    /// Remove these wires.
    pub fn remove_wires(&mut self, mut which: Vec<usize>) {
        which.sort_unstable();
        which.dedup();
        let mut touched = Vec::new();
        for &i in which.iter().rev() {
            let w = self.wires.remove(i);
            touched.extend([w.src, w.dst]);
        }
        self.relayout_each(&touched);
    }

    /// The wires at node `i`.
    pub fn wires_of(&self, i: usize) -> Vec<usize> {
        (0..self.wires.len())
            .filter(|&w| self.wires[w].src == i || self.wires[w].dst == i)
            .collect()
    }

    /// The edit dialog's OK. Only what changed is written into the record.
    pub fn edit_wire(&mut self, i: usize, parameter: &str, delay: f64, once: bool) -> bool {
        let w = &mut self.wires[i];
        let c = w.connection();
        let Value::Object(rec) = &mut w.record else {
            return false;
        };
        let mut changed = false;
        if c.parameter != parameter {
            rec.insert("parameter", Value::Str(parameter.into()));
            changed = true;
        }
        if c.delay != delay {
            rec.insert("delay", Value::Float(delay));
            changed = true;
        }
        if c.fire_once != once {
            rec.insert("fire_once", Value::Bool(once));
            changed = true;
        }
        changed
    }

    /// A wire's tooltip (`ConnectionItem.describe`).
    pub fn describe(&self, i: usize) -> String {
        let w = &self.wires[i];
        let mut line = format!(
            "{}.{}  \u{2192}  {}.{}",
            self.nodes[w.src].name, w.output, self.nodes[w.dst].name, w.input
        );
        let detail = w.label();
        if !detail.is_empty() {
            line += "\n";
            line += &detail;
        }
        if w.by_name() {
            line += "\naddressed by name (a rename will break this wire)";
        }
        line
    }

    pub fn undrawable_count(&self) -> usize {
        self.kept.iter().map(|k| k.records.len()).sum()
    }

    /// One line for each connection without a wire, sorted.
    pub fn undrawable_report(&self, w: &World) -> Vec<String> {
        let mut lines = Vec::new();
        for k in &self.kept {
            let src = Self::live(w, &k.id, k.object)
                .map(|o| name_of(w, o))
                .unwrap_or_default();
            let src = if src.is_empty() {
                "<unnamed>".to_string()
            } else {
                src
            };
            for r in &k.records {
                lines.push(match OutputConnection::from_value(r) {
                    Err(_) => format!("{src}: a connection in an old raw format"),
                    Ok(c) => format!(
                        "{src}.{} \u{2192} {}.{}",
                        c.output_name,
                        if c.target_name.is_empty() {
                            "<none>"
                        } else {
                            &c.target_name
                        },
                        c.input_name
                    ),
                });
            }
        }
        lines.sort();
        lines
    }

    /// The object now in the map for one the graph holds, by its UUID.
    fn live(w: &World, id: &str, o: ObjectRef) -> Option<ObjectRef> {
        if id.is_empty() {
            return props_of(w, o).map(|_| o);
        }
        w.lookup_id(id)
    }

    /// `rebind_entities`: the graph's objects found again in the map; how
    /// many are no longer there.
    pub fn rebind(&mut self, w: &World) -> usize {
        let mut gone = 0;
        for n in &mut self.nodes {
            match Self::live(w, &n.id, n.object) {
                Some(o) => n.object = o,
                None => gone += 1,
            }
        }
        for k in &mut self.kept {
            if let Some(o) = Self::live(w, &k.id, k.object) {
                k.object = o;
            }
        }
        gone
    }

    /// `apply_to_entities`: each entity's wires, then the connections the
    /// graph could not draw. Only entities whose list changes are written.
    pub fn apply(&mut self, w: &World) -> Applied {
        let mut out = Applied {
            skipped: self.rebind(w),
            ..Default::default()
        };
        let held = self
            .nodes
            .iter()
            .map(|n| (&n.id, n.object))
            .chain(self.kept.iter().map(|k| (&k.id, k.object)));
        let (mut any, mut alive) = (false, false);
        for (id, o) in held {
            any = true;
            alive |= Self::live(w, id, o).is_some();
        }
        if any && !alive {
            out.gone = true;
            return out;
        }
        let mut lists: Vec<Vec<Value>> = vec![Vec::new(); self.nodes.len()];
        for wire in &self.wires {
            let n = &self.nodes[wire.src];
            if Self::live(w, &n.id, n.object).is_some() {
                out.count += 1;
                lists[wire.src].push(wire.record.clone());
            }
        }
        let mut kept: HashMap<ObjectRef, &[Value]> = self
            .kept
            .iter()
            .map(|k| (k.object, k.records.as_slice()))
            .collect();
        // An entity without a node has only connections the graph left alone.
        for (i, mut list) in lists.into_iter().enumerate() {
            let n = &self.nodes[i];
            let Some(o) = Self::live(w, &n.id, n.object) else {
                continue;
            };
            list.extend(kept.remove(&o).into_iter().flatten().cloned());
            if list != connections_of(w, o) {
                out.writes.push((o, list));
            }
        }
        self.place_all();
        out
    }
}
