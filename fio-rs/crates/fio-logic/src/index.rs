//! The reverse index ("who targets whom") and connection validation of
//! `editor/io_system.py`: `build_target_index`, `target_index`,
//! `find_targeting_sources`, `count_incoming_connections`,
//! `linked_entity_names`, `validate_connection`,
//! `validate_scene_connections`, `validate_all_scene_connections`.
//!
//! The index files *entities* (handles), never names: a source's name is
//! read live at lookup time, so a rename cannot leave it stale.

use std::collections::{BTreeSet, HashMap};

use fio_json::{Map, Value};

use crate::connection::{io_revision, OutputConnection};
use crate::groups::GroupScene;
use crate::manager::{entity_type_for_io, EntityKind, EntityRef};
use crate::pystr::py_str;
use crate::registry::{IoDef, IoRegistry, GENERIC_INPUTS, SOLID_TOOL_TYPES};

/// One entity as the index and validation see it.
#[derive(Clone, Copy)]
pub struct SceneEntity<'a> {
    pub entity: EntityRef,
    pub kind: EntityKind,
    pub props: &'a Map,
    pub connections: &'a [OutputConnection],
    /// `solid_tool_kind` for a brush (`"clip"`/`"nodraw"`).
    pub solid_tool: Option<&'static str>,
}

impl<'a> SceneEntity<'a> {
    pub fn io_type(&self) -> String {
        entity_type_for_io(Some(self.kind), Some(self.props), self.solid_tool)
    }
    fn name(&self) -> Option<String> {
        match self.props.get("name") {
            Some(v) if v.truthy() => Some(py_str(v)),
            _ => None,
        }
    }
    fn id(&self) -> Option<String> {
        match self.props.get("id") {
            Some(v) if v.truthy() => Some(py_str(v)),
            _ => None,
        }
    }
}

/// One source filed under a target key.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexEntry {
    pub source: EntityRef,
    /// `"I/O: <output>"`, or for the legacy `target` property the source's
    /// role (`"trigger"` / `"mover"`).
    pub label: String,
    /// The connection: `(source, index in its list)`; `None` for the legacy
    /// `target` property.
    pub connection: Option<(EntityRef, usize)>,
    /// The connection's input name (`""` for a legacy entry).
    pub input_name: String,
    /// The wire's UUID is another object's: its name says nothing.
    pub elsewhere: bool,
}

/// `build_target_index(brushes, things)`.
#[derive(Clone, Debug, Default)]
pub struct TargetIndex {
    map: HashMap<String, Vec<IndexEntry>>,
}

fn output_label(c: &OutputConnection) -> String {
    format!(
        "I/O: {}",
        if c.output_name.is_empty() {
            "?"
        } else {
            &c.output_name
        }
    )
}

impl TargetIndex {
    pub fn build(brushes: &[SceneEntity<'_>], things: &[SceneEntity<'_>]) -> TargetIndex {
        let ids: std::collections::HashSet<&str> = brushes
            .iter()
            .chain(things)
            .filter_map(|s| s.props.get("id").and_then(Value::as_str))
            .filter(|i| !i.is_empty())
            .collect();
        Self::build_of(brushes, things, |id| ids.contains(id))
    }

    /// [`TargetIndex::build`] from the entities that aim at something alone;
    /// `known`: whether any entity of the scene has that id.
    pub fn build_of(
        brushes: &[SceneEntity<'_>],
        things: &[SceneEntity<'_>],
        known: impl Fn(&str) -> bool,
    ) -> TargetIndex {
        let mut map: HashMap<String, Vec<IndexEntry>> = HashMap::new();
        let mut add = |key: &str, entry: IndexEntry| {
            if !key.is_empty() {
                map.entry(key.to_string()).or_default().push(entry);
            }
        };
        for (is_brush, list) in [(true, brushes), (false, things)] {
            for s in list {
                if is_brush {
                    if let Some(legacy) = s.props.get("target").filter(|v| v.truthy()) {
                        let flag = |k: &str| s.props.get(k).map(Value::truthy).unwrap_or(false);
                        let src_type = if flag("is_trigger") {
                            Some("trigger")
                        } else if flag("is_mover") {
                            Some("mover")
                        } else {
                            None
                        };
                        if let Some(t) = src_type {
                            add(
                                &py_str(legacy),
                                IndexEntry {
                                    source: s.entity,
                                    label: t.into(),
                                    connection: None,
                                    input_name: String::new(),
                                    elsewhere: false,
                                },
                            );
                        }
                    }
                }
                for (i, c) in s.connections.iter().enumerate() {
                    let entry = IndexEntry {
                        source: s.entity,
                        label: output_label(c),
                        connection: Some((s.entity, i)),
                        input_name: c.input_name.clone(),
                        elsewhere: false,
                    };
                    add(&c.target_id, entry.clone());
                    if !c.target_name.is_empty() && c.target_name != c.target_id {
                        let elsewhere = known(&c.target_id);
                        add(&c.target_name, IndexEntry { elsewhere, ..entry });
                    }
                }
            }
        }
        TargetIndex { map }
    }

    pub fn get(&self, key: &str) -> &[IndexEntry] {
        self.map.get(key).map(Vec::as_slice).unwrap_or(&[])
    }

    /// `_incoming(...)`: every entry pointing at one entity, each once
    /// (a connection filed under both its id and its name is one wire).
    pub fn incoming(&self, target_name: &str, target_id: &str) -> Vec<&IndexEntry> {
        if target_name.is_empty() && target_id.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut seen: BTreeSet<(EntityRef, Option<usize>, String)> = BTreeSet::new();
        for key in [target_id, target_name] {
            if key.is_empty() {
                continue;
            }
            for e in self.get(key) {
                // As the wire is resolved: by UUID first (its own is under
                // `target_id`, already), by name only when that finds nothing.
                if e.elsewhere && !target_id.is_empty() {
                    continue;
                }
                let ident = match e.connection {
                    Some((src, i)) => (src, Some(i), String::new()),
                    None => (e.source, None, e.label.clone()),
                };
                if seen.insert(ident) {
                    out.push(e);
                }
            }
        }
        out
    }

    /// `find_targeting_sources(...)`: `(source name, label)`, the name read
    /// live through `name_of` (`'unnamed'` when it has none).
    pub fn find_targeting_sources(
        &self,
        target_name: &str,
        target_id: &str,
        name_of: impl Fn(EntityRef) -> String,
    ) -> Vec<(String, String)> {
        self.incoming(target_name, target_id)
            .into_iter()
            .map(|e| (name_of(e.source), e.label.clone()))
            .collect()
    }

    /// `count_incoming_connections(...)`: connections calling `input_name`
    /// (any input when empty) on one entity.
    pub fn count_incoming_connections(
        &self,
        target_name: &str,
        target_id: &str,
        input_name: &str,
    ) -> usize {
        let wanted = input_name.to_lowercase();
        self.incoming(target_name, target_id)
            .into_iter()
            .filter(|e| e.connection.is_some())
            .filter(|e| wanted.is_empty() || e.input_name.to_lowercase() == wanted)
            .count()
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }
}

/// `target_index(brushes, things)`: rebuilt when the connection revision,
/// the scene's counts or the caller's scene epoch change.
#[derive(Default)]
pub struct TargetIndexCache {
    key: Option<(u64, usize, usize, u64)>,
    index: TargetIndex,
}

impl TargetIndexCache {
    pub fn get(
        &mut self,
        brushes: &[SceneEntity<'_>],
        things: &[SceneEntity<'_>],
        scene_epoch: u64,
    ) -> &TargetIndex {
        let key = (io_revision(), brushes.len(), things.len(), scene_epoch);
        if self.key != Some(key) {
            self.index = TargetIndex::build(brushes, things);
            self.key = Some(key);
        }
        &self.index
    }
}

/// `linked_entity_names(brushes, things)`: names of entities that are wired.
pub fn linked_entity_names(
    index: &TargetIndex,
    brushes: &[SceneEntity<'_>],
    things: &[SceneEntity<'_>],
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for b in brushes {
        if let Some(name) = b.name() {
            let wired = !b.connections.is_empty()
                || b.props.get("target").map(Value::truthy).unwrap_or(false)
                || index.contains_key(&name)
                || b.id().map(|i| index.contains_key(&i)).unwrap_or(false);
            if wired {
                names.insert(name);
            }
        }
    }
    for t in things {
        if let Some(name) = t.name() {
            let wired = !t.connections.is_empty()
                || index.contains_key(&name)
                || t.id().map(|i| index.contains_key(&i)).unwrap_or(false);
            if wired {
                names.insert(name);
            }
        }
    }
    names
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

pub const PROBLEM_MISSING_TARGET: &str = "missing_target";
pub const PROBLEM_UNKNOWN_INPUT: &str = "unknown_input";
pub const PROBLEM_UNKNOWN_OUTPUT: &str = "unknown_output";

/// What a connection's target resolved to.
#[derive(Clone, Debug)]
pub enum ResolvedTarget {
    Missing,
    /// An entity: its I/O type and the inputs it has of its own.
    Entity {
        io_type: String,
        own_inputs: Vec<IoDef>,
    },
    /// `GroupTarget`: the group's name and its members' I/O types.
    Group {
        name: String,
        member_types: Vec<String>,
    },
}

fn lower_set<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    names.into_iter().map(str::to_lowercase).collect()
}

/// `validate_connection(conn, entity, target, source_type)`:
/// `[(code, message)]`. `source_type` is the source's I/O type (`None` for
/// no source), `source_own_outputs` the outputs it has of its own.
pub fn validate_connection(
    registry: &IoRegistry,
    conn: &OutputConnection,
    source_type: Option<&str>,
    source_own_outputs: &[IoDef],
    target: &ResolvedTarget,
) -> Vec<(&'static str, String)> {
    let mut problems = Vec::new();
    let input = &conn.input_name;
    match target {
        ResolvedTarget::Missing => problems.push((
            PROBLEM_MISSING_TARGET,
            format!(
                "targets '{}', which is not in this map",
                if conn.target_name.is_empty() {
                    "<unnamed>"
                } else {
                    &conn.target_name
                }
            ),
        )),
        ResolvedTarget::Group { name, member_types } => {
            if !member_types.is_empty()
                && member_types.iter().all(|t| registry.is_registered_type(t))
            {
                let mut accepted: BTreeSet<String> = if member_types
                    .iter()
                    .any(|t| !SOLID_TOOL_TYPES.contains(&t.as_str()))
                {
                    GENERIC_INPUTS.iter().map(|s| s.to_string()).collect()
                } else {
                    BTreeSet::new()
                };
                for t in member_types {
                    accepted.extend(registry.get_inputs(t).iter().map(|d| d.name.to_lowercase()));
                }
                if !accepted.contains(&input.to_lowercase()) {
                    problems.push((
                        PROBLEM_UNKNOWN_INPUT,
                        format!(
                            "calls '{}', which no member of group '{}' accepts",
                            input, name
                        ),
                    ));
                }
            }
        }
        ResolvedTarget::Entity {
            io_type,
            own_inputs,
        } => {
            if registry.is_registered_type(io_type) {
                let defs = registry.entity_inputs(io_type, own_inputs);
                let mut accepted = lower_set(defs.iter().map(|d| d.name.as_str()));
                if !SOLID_TOOL_TYPES.contains(&io_type.as_str()) {
                    accepted.extend(GENERIC_INPUTS.iter().map(|s| s.to_string()));
                }
                if !accepted.contains(&input.to_lowercase()) {
                    problems.push((
                        PROBLEM_UNKNOWN_INPUT,
                        format!(
                            "calls '{}', which {} entities do not accept",
                            input, io_type
                        ),
                    ));
                }
            }
        }
    }
    if let Some(st) = source_type {
        if !st.is_empty() && registry.is_registered_type(st) {
            let mut declared = lower_set(registry.get_outputs(st).iter().map(|d| d.name.as_str()));
            declared.extend(source_own_outputs.iter().map(|d| d.name.to_lowercase()));
            if !declared.contains(&conn.output_name.to_lowercase()) {
                problems.push((
                    PROBLEM_UNKNOWN_OUTPUT,
                    format!(
                        "fires '{}', which {} entities do not have",
                        conn.output_name, st
                    ),
                ));
            }
        }
    }
    problems
}

/// One problem in a scene: `(source, connection index, code, message)`.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneProblem {
    pub source: EntityRef,
    pub connection: usize,
    pub code: &'static str,
    pub message: String,
}

/// The inputs and outputs of one entity's own, beyond its type's.
pub type OwnIo<'a> = &'a dyn Fn(EntityRef) -> (Vec<IoDef>, Vec<IoDef>);

/// [`OwnIo`] for a scene without any.
pub fn no_own_io(_: EntityRef) -> (Vec<IoDef>, Vec<IoDef>) {
    (Vec::new(), Vec::new())
}

/// `validate_scene_connections(brushes, things, ...)` with the default
/// resolution: id (last entity with that id wins, as the Python dict does),
/// group id, name, group name -- groups from `groups` when given, else the
/// brush groups of the scene alone (the Python default has no visgroups).
/// `own_io` gives the inputs and outputs an entity has beyond its type's
/// (`_entity_extras`: a brush's GUI faces).
pub fn validate_scene_connections(
    registry: &IoRegistry,
    brushes: &[SceneEntity<'_>],
    things: &[SceneEntity<'_>],
    groups: Option<&GroupScene<'_>>,
    own_io: OwnIo<'_>,
) -> Vec<SceneProblem> {
    let all: Vec<&SceneEntity<'_>> = brushes.iter().chain(things.iter()).collect();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for (i, s) in all.iter().enumerate() {
        if let Some(id) = s.id() {
            by_id.insert(id, i);
        }
        if let Some(n) = s.name() {
            by_name.insert(n, i);
        }
    }
    let brush_pairs: Vec<(EntityRef, &Map)> = brushes.iter().map(|s| (s.entity, s.props)).collect();
    let thing_pairs: Vec<(EntityRef, &Map)> = things.iter().map(|s| (s.entity, s.props)).collect();
    let default_groups = GroupScene {
        visgroups: &[],
        brushes: &brush_pairs,
        things: &thing_pairs,
    };
    let gs = groups.copied().unwrap_or(default_groups);
    let rows: HashMap<EntityRef, usize> =
        all.iter().enumerate().map(|(i, s)| (s.entity, i)).collect();
    let type_of = |e: EntityRef| -> String {
        rows.get(&e)
            .map(|&i| all[i].io_type())
            .unwrap_or_else(|| "unknown".into())
    };
    let entity = |i: usize| ResolvedTarget::Entity {
        io_type: all[i].io_type(),
        own_inputs: own_io(all[i].entity).0,
    };
    let group_target = |name: &str, gid: &str| -> Option<ResolvedTarget> {
        let members = if gid.is_empty() {
            gs.members_by_name(name)?
        } else {
            gs.members_by_id(gid)?
        };
        let gname = if gid.is_empty() {
            name.to_string()
        } else {
            let n = gs.group_name_of(gid);
            if n.is_empty() {
                name.to_string()
            } else {
                n
            }
        };
        Some(ResolvedTarget::Group {
            name: gname,
            member_types: members.into_iter().map(type_of).collect(),
        })
    };
    let resolve = |c: &OutputConnection| -> ResolvedTarget {
        if !c.target_id.is_empty() {
            if let Some(&i) = by_id.get(&c.target_id) {
                return entity(i);
            }
            if let Some(g) = group_target("", &c.target_id) {
                return g;
            }
        }
        if let Some(&i) = by_name.get(&c.target_name) {
            return entity(i);
        }
        if !c.target_name.is_empty() {
            if let Some(g) = group_target(&c.target_name, "") {
                return g;
            }
        }
        ResolvedTarget::Missing
    };
    let mut report = Vec::new();
    for s in &all {
        if s.connections.is_empty() {
            continue;
        }
        let st = s.io_type();
        let own_outputs = own_io(s.entity).1;
        for (i, c) in s.connections.iter().enumerate() {
            let target = resolve(c);
            for (code, message) in
                validate_connection(registry, c, Some(&st), &own_outputs, &target)
            {
                report.push(SceneProblem {
                    source: s.entity,
                    connection: i,
                    code,
                    message,
                });
            }
        }
    }
    report
}

/// A PathNode `next_node` problem.
#[derive(Clone, Debug, PartialEq)]
pub struct PathNodeProblem {
    pub source: EntityRef,
    pub next_node: String,
    pub code: &'static str,
    pub message: String,
}

/// `validate_all_scene_connections(...)`.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphReport {
    pub io_count: usize,
    pub pathnode_count: usize,
    pub io_problems: Vec<SceneProblem>,
    pub pathnode_problems: Vec<PathNodeProblem>,
}

impl GraphReport {
    pub fn total(&self) -> usize {
        self.io_count + self.pathnode_count
    }
}

fn squashed_type(props: &Map) -> String {
    props
        .get("type")
        .map(py_str)
        .unwrap_or_default()
        .replace('_', "")
        .to_lowercase()
}

pub fn validate_all_scene_connections(
    registry: &IoRegistry,
    brushes: &[SceneEntity<'_>],
    things: &[SceneEntity<'_>],
    groups: Option<&GroupScene<'_>>,
    own_io: OwnIo<'_>,
) -> GraphReport {
    let io_problems = validate_scene_connections(registry, brushes, things, groups, own_io);
    let io_count = brushes
        .iter()
        .chain(things.iter())
        .map(|s| s.connections.len())
        .sum();
    let mut by_name: HashMap<String, &SceneEntity<'_>> = HashMap::new();
    for s in brushes.iter().chain(things.iter()) {
        if let Some(n) = s.name() {
            by_name.insert(n, s);
        }
    }
    let mut pathnode_count = 0;
    let mut pathnode_problems = Vec::new();
    for t in things {
        if squashed_type(t.props) != "pathnode" {
            continue;
        }
        let next = match t.props.get("next_node") {
            Some(v) if v.truthy() => py_str(v),
            _ => continue,
        };
        pathnode_count += 1;
        let source_name = t
            .props
            .get("name")
            .map(py_str)
            .unwrap_or_else(|| "<unnamed>".into());
        match by_name.get(&next) {
            None => pathnode_problems.push(PathNodeProblem {
                source: t.entity,
                next_node: next.clone(),
                code: "missing_pathnode_target",
                message: format!(
                    "PathNode '{}' points to missing PathNode '{}'.",
                    source_name, next
                ),
            }),
            Some(target) if squashed_type(target.props) != "pathnode" => {
                pathnode_problems.push(PathNodeProblem {
                    source: t.entity,
                    next_node: next.clone(),
                    code: "invalid_pathnode_target",
                    message: format!(
                        "PathNode '{}' points to '{}', which is not a PathNode.",
                        source_name, next
                    ),
                })
            }
            _ => {}
        }
    }
    GraphReport {
        io_count,
        pathnode_count,
        io_problems,
        pathnode_problems,
    }
}

/// `IOLink`: one wire between two live entities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoLink {
    pub source: EntityRef,
    pub target: EntityRef,
    pub output_name: String,
    pub input_name: String,
}

/// `resolve_entity_links(entity, ...)`: every wire out of and into one
/// entity. Out: its connections resolved like the dispatcher (id, group id,
/// name, group name). In: the reverse index (legacy `target` as output
/// `target`). Self-loops and unresolved wires are left out.
pub fn resolve_entity_links(
    entity: &SceneEntity<'_>,
    index: &TargetIndex,
    find_by_id: impl Fn(&str) -> Option<EntityRef>,
    find_by_name: impl Fn(&str) -> Option<EntityRef>,
    find_group: impl Fn(&str, &str) -> Option<Vec<EntityRef>>,
    connection_of: impl Fn(EntityRef, usize) -> Option<(String, String)>,
) -> Vec<IoLink> {
    let mut links = Vec::new();
    for c in entity.connections {
        let (tid, tname) = (&c.target_id, &c.target_name);
        let mut targets: Option<Vec<EntityRef>> = None;
        let mut target = if !tid.is_empty() {
            find_by_id(tid)
        } else {
            None
        };
        if target.is_none() && !tid.is_empty() {
            targets = find_group("", tid);
        }
        if target.is_none() && targets.is_none() && !tname.is_empty() {
            target = find_by_name(tname);
        }
        if target.is_none() && targets.is_none() && !tname.is_empty() {
            targets = find_group(tname, "");
        }
        if let Some(t) = target {
            targets = Some(vec![t]);
        }
        let out = if c.output_name.is_empty() {
            "?".to_string()
        } else {
            c.output_name.clone()
        };
        for m in targets.unwrap_or_default() {
            if m != entity.entity {
                links.push(IoLink {
                    source: entity.entity,
                    target: m,
                    output_name: out.clone(),
                    input_name: c.input_name.clone(),
                });
            }
        }
    }
    let name = entity.name().unwrap_or_default();
    let id = entity.id().unwrap_or_default();
    for e in index.incoming(&name, &id) {
        if e.source == entity.entity {
            continue;
        }
        match e.connection {
            None => links.push(IoLink {
                source: e.source,
                target: entity.entity,
                output_name: "target".into(),
                input_name: String::new(),
            }),
            Some((src, i)) => {
                let (out, inp) = connection_of(src, i).unwrap_or_default();
                links.push(IoLink {
                    source: e.source,
                    target: entity.entity,
                    output_name: if out.is_empty() { "?".into() } else { out },
                    input_name: inp,
                });
            }
        }
    }
    links
}
