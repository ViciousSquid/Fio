//! The data-driven class registry: one [`EntityClass`] descriptor per entity
//! type, construction (`cls(pos, properties)`), `Thing.from_dict`, and the
//! legacy-string healing that both load and save apply.

use crate::env::EntityEnv;
use crate::io::{ConnectionError, OutputConnection};
use crate::literal::{heal_string, Healed};
use crate::naming::{IdGen, Namer, SequentialIds};
use crate::pyval::{py_float, py_float_from_str};
use crate::thing::Thing;
use fio_json::{Map, Value};
use fio_logic::values::StateMap;
use fio_logic::StoreRegistry;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// An `__init__`: mutates the properties under construction. Call
/// [`Ctor::super_init`] where the Python calls `super().__init__`.
pub type InitFn = fn(&mut Ctor<'_>);
/// A `__new__` that may build another class instead (Prop → prop_physics):
/// given the properties, the name of the class to build, or `None`.
pub type AdoptFn = fn(&Map) -> Option<&'static str>;
/// Runs after the base `duplicate()` (Effect: new seed; Unresolved: record).
pub type DuplicateFn = fn(&mut Thing);
/// A `to_dict` override, given the thing (call [`Thing::base_to_dict`] for
/// `super().to_dict()`).
pub type ToDictFn = fn(&Thing) -> Value;

/// One entity class, as a Python `Thing` subclass declares it.
#[derive(Clone, Debug)]
pub struct EntityClass {
    /// The Python class name: the naming-counter key (`Light_3`) and the
    /// `ENTITY_TYPES` key.
    pub name: String,
    /// An explicit `map_type` class attribute (inherited by subclasses, as a
    /// Python class attribute is). Without one the token is `name.lower()`.
    pub map_type: Option<String>,
    /// The base class's name; `None` only for the root `Thing`.
    pub parent: Option<String>,
    pub init: InitFn,
    /// `__new__`; exact-class only (Prop's checks `cls is Prop`).
    pub adopt: Option<AdoptFn>,
    /// Inherited by subclasses.
    pub after_duplicate: Option<DuplicateFn>,
    /// Inherited by subclasses.
    pub to_dict: Option<ToDictFn>,
    /// Listed in `ENTITY_TYPES` (placeable from the editor palette).
    pub placeable: bool,
    /// `ENTITY_CATEGORIES` group to list it under, if any.
    pub category: Option<String>,
    /// For [`declarative_init`]: `self.properties['type'] = ...` after the
    /// base init, when set.
    pub forced_type: Option<String>,
    /// For [`declarative_init`]: `setdefault`s in order after the base init.
    pub declared: Map,
}

impl EntityClass {
    /// A class with an `__init__` written in Rust.
    pub fn new(name: &str, parent: &str, init: InitFn) -> Self {
        Self {
            name: name.into(),
            map_type: None,
            parent: Some(parent.into()),
            init,
            adopt: None,
            after_duplicate: None,
            to_dict: None,
            placeable: false,
            category: None,
            forced_type: None,
            declared: Map::new(),
        }
    }

    /// The common plugin shape: `super().__init__()`, optionally
    /// `properties['type'] = forced_type`, then `setdefault` each of
    /// `defaults` in order.
    pub fn declarative(name: &str, parent: &str, forced_type: Option<&str>, defaults: Map) -> Self {
        let mut c = Self::new(name, parent, declarative_init);
        c.forced_type = forced_type.map(String::from);
        c.declared = defaults;
        c
    }

    pub fn map_type(mut self, t: &str) -> Self {
        self.map_type = Some(t.into());
        self
    }
    pub fn placeable(mut self, category: Option<&str>) -> Self {
        self.placeable = true;
        self.category = category.map(String::from);
        self
    }
}

/// The init of [`EntityClass::declarative`] classes.
pub fn declarative_init(c: &mut Ctor<'_>) {
    c.super_init();
    let level = c.level.clone();
    if let Some(t) = &level.class.forced_type {
        c.set("type", Value::Str(t.clone()));
    }
    for (k, v) in level.class.declared.iter() {
        c.setdefault(k, v.clone());
    }
}

/// A registered class: its descriptor, resolved inheritance, type token and
/// defaults.
#[derive(Debug)]
pub struct ClassInfo {
    pub class: EntityClass,
    pub parent: Option<Arc<ClassInfo>>,
    /// The token `from_dict` matches (`getattr(c, 'map_type', name.lower())`).
    pub token: String,
    /// `_class_defaults(cls)`: the properties of a probe instance built with
    /// name and id `"\0probe"`, in insertion order (including
    /// `_io_connections: []`, as the Python probe's dict has it).
    pub defaults: Map,
}

impl ClassInfo {
    pub fn name(&self) -> &str {
        &self.class.name
    }
    /// `isinstance(x, <class named name>)`.
    pub fn is_a(&self, name: &str) -> bool {
        let mut c = Some(self);
        while let Some(ci) = c {
            if ci.class.name == name {
                return true;
            }
            c = ci.parent.as_deref();
        }
        false
    }
    fn inherited<T: Copy>(&self, f: impl Fn(&EntityClass) -> Option<T>) -> Option<T> {
        let mut c = Some(self);
        while let Some(ci) = c {
            if let Some(v) = f(&ci.class) {
                return Some(v);
            }
            c = ci.parent.as_deref();
        }
        None
    }
    pub(crate) fn to_dict_hook(&self) -> Option<ToDictFn> {
        self.inherited(|c| c.to_dict)
    }
    pub(crate) fn duplicate_hook(&self) -> Option<DuplicateFn> {
        self.inherited(|c| c.after_duplicate)
    }
}

/// What a world owns for entity identity: naming counters, the id source,
/// and the LogicState store registry.
pub struct EntityContext {
    pub namer: Namer,
    pub ids: Box<dyn IdGen>,
    pub stores: StoreRegistry,
}

impl EntityContext {
    pub fn new(ids: Box<dyn IdGen>) -> Self {
        Self {
            namer: Namer::new(),
            ids,
            stores: StoreRegistry::new(),
        }
    }
    /// Deterministic ids (see [`SequentialIds`]).
    pub fn deterministic() -> Self {
        Self::new(Box::new(SequentialIds::new()))
    }
}

impl fmt::Debug for EntityContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EntityContext")
            .field("namer", &self.namer)
            .field("stores", &self.stores)
            .finish()
    }
}

/// Why a record or a construction was refused. Each is a case where the
/// Python raises (and the editor's load fails) rather than skipping.
#[derive(Clone, Debug, PartialEq)]
pub enum ThingError {
    /// The record is not a dict.
    NotAnObject,
    /// A truthy `type` that is not a string (`.replace` raises).
    TypeNotString(Value),
    /// A `pos` that `TrackedPosition` (or `float()` on save) cannot read.
    BadPos(Value),
    /// A truthy `io_connections` that is not a list.
    BadIoList(Value),
    BadConnection(usize, ConnectionError),
    /// A raw, non-empty `_io_connections` property with no `io_connections`
    /// to replace it: the Python save calls `.to_dict()` on its items and
    /// fails. Refused at load here.
    RawIoConnections(Value),
    UnknownClass(String),
    Register(String),
}

impl fmt::Display for ThingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ThingError {}

/// A constructor in progress: the `self` of a Python `__init__`.
pub struct Ctor<'a> {
    /// The class being built (`type(self)`).
    pub class: Arc<ClassInfo>,
    /// The class whose init is running (for `super_init`).
    pub level: Arc<ClassInfo>,
    pub pos: Value,
    pub props: Map,
    pub env: &'a EntityEnv,
    pub cx: &'a mut EntityContext,
    /// Prop.__new__ redirected a Prop record here (`_adopted_prop_record`).
    pub adopted: bool,
    pub unresolved_record: Option<Map>,
    pub runtime_data: Option<StateMap>,
    pub(crate) tuples: Vec<(String, Value, String)>,
}

impl<'a> Ctor<'a> {
    /// `super().__init__(pos, properties)`.
    pub fn super_init(&mut self) {
        let here = self.level.clone();
        if let Some(parent) = here.parent.clone() {
            self.level = parent.clone();
            (parent.class.init)(self);
            self.level = here;
        }
    }
    /// `type(self) is <name>`.
    pub fn is_exactly(&self, name: &str) -> bool {
        self.class.class.name == name
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.props.get(key)
    }
    pub fn has(&self, key: &str) -> bool {
        self.props.contains_key(key)
    }
    pub fn setdefault(&mut self, key: &str, v: Value) {
        if !self.props.contains_key(key) {
            self.props.insert(key, v);
        }
    }
    pub fn set(&mut self, key: &str, v: Value) {
        self.tuples.retain(|(k, _, _)| k != key);
        self.props.insert(key, v);
    }
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        self.tuples.retain(|(k, _, _)| k != key);
        self.props.remove(key)
    }
}

/// `_heal_legacy_strings(cls, properties)` with `cls`'s probe defaults:
/// a string is parsed with `literal_eval` only where the class declares a
/// non-string, non-None default for that key. Returns the healed map and the
/// keys that became Python tuples (key, in-memory list, saved `str()`).
pub fn heal_legacy_strings(defaults: &Map, props: &Map) -> (Map, Vec<(String, Value, String)>) {
    heal_legacy_strings_owned(defaults, props.clone())
}

/// [`heal_legacy_strings`] in place: the values are healed where they are
/// (keys and their order unchanged), nothing copied.
pub fn heal_legacy_strings_owned(
    defaults: &Map,
    mut props: Map,
) -> (Map, Vec<(String, Value, String)>) {
    let mut tuples = Vec::new();
    for (k, v) in props.iter_mut() {
        let Value::Str(s) = &*v else { continue };
        if !defaults
            .get(k)
            .is_some_and(|d| !matches!(d, Value::Null | Value::Str(_)))
        {
            continue;
        }
        match heal_string(s) {
            Healed::Unchanged => {}
            Healed::Value(x) => *v = x,
            Healed::Tuple(x, repr) => {
                tuples.push((k.to_string(), x.clone(), repr));
                *v = x;
            }
        }
    }
    (props, tuples)
}

/// `TrackedPosition.__set__`: a list is kept as it is (ints stay ints);
/// anything else must index as three floats. `None` is `[0, 0, 0]`.
pub fn normalise_pos(pos: Option<&Value>) -> Result<Value, ThingError> {
    match pos {
        None | Some(Value::Null) => Ok(Value::Array(vec![
            Value::Int(0),
            Value::Int(0),
            Value::Int(0),
        ])),
        Some(Value::Array(_)) => Ok(pos.unwrap().clone()),
        Some(Value::Str(s)) => {
            let chars: Vec<char> = s.chars().take(3).collect();
            if chars.len() < 3 {
                return Err(ThingError::BadPos(pos.unwrap().clone()));
            }
            let mut out = Vec::new();
            for c in chars {
                out.push(Value::Float(
                    py_float_from_str(&c.to_string())
                        .ok_or_else(|| ThingError::BadPos(pos.unwrap().clone()))?,
                ));
            }
            Ok(Value::Array(out))
        }
        Some(other) => Err(ThingError::BadPos(other.clone())),
    }
}

/// `legacy_model_properties`: a pre-Prop `Model` record's properties.
pub fn legacy_model_properties(props: &Map) -> Map {
    let mut out = Map::new();
    out.insert("render_mode", "model".into());
    out.insert("no_collision", false.into());
    out.insert("collision_shape", "aabb".into());
    out.insert("carry_enabled", false.into());
    for (k, v) in props.iter() {
        out.insert(k.clone(), v.clone());
    }
    out.insert("type", "prop".into());
    out
}

/// The entity class registry (`find_subclasses(Thing)`, `ENTITY_TYPES`,
/// `ENTITY_CATEGORIES`).
#[derive(Debug)]
pub struct Registry {
    env: EntityEnv,
    classes: Vec<Arc<ClassInfo>>,
    by_name: HashMap<String, usize>,
    /// `find_subclasses(Thing)` order: depth first, children in registration
    /// order. The root is not part of it.
    match_order: Vec<usize>,
    entity_types: Vec<String>,
    categories: Vec<(String, Vec<String>)>,
}

impl Registry {
    /// A registry holding only the root `Thing`.
    pub fn empty(env: EntityEnv) -> Self {
        let mut r = Self {
            env,
            classes: Vec::new(),
            by_name: HashMap::new(),
            match_order: Vec::new(),
            entity_types: Vec::new(),
            categories: Vec::new(),
        };
        let mut root = EntityClass::new("Thing", "", crate::core_types::thing_init);
        root.parent = None;
        r.register(root).expect("root registers");
        r
    }

    /// Every core class of `editor/things.py`, `engine/prop_entity.py` and
    /// `engine/effect_entity.py`, with Python's `ENTITY_TYPES` and
    /// `ENTITY_CATEGORIES`.
    pub fn core(env: EntityEnv) -> Self {
        let mut r = Self::empty(env);
        for c in crate::core_types::core_classes() {
            r.register(c).expect("core class registers");
        }
        r.entity_types = crate::core_types::ENTITY_TYPES
            .iter()
            .map(|s| s.to_string())
            .collect();
        r.categories = crate::core_types::ENTITY_CATEGORIES
            .iter()
            .map(|(c, names)| (c.to_string(), names.iter().map(|s| s.to_string()).collect()))
            .collect();
        // World streaming's switch entity: core here (Python registers it
        // from a plugin, after the core classes -- the same place in
        // `ENTITY_TYPES` and `ENTITY_CATEGORIES`).
        r.register(crate::core_types::streaming_switch_class())
            .expect("BigWorld registers");
        for c in crate::goals::classes() {
            r.register(c).expect("goals register");
        }
        r.register(crate::dice::class())
            .expect("LogicDice registers");
        r.register(crate::swap::class())
            .expect("LogicSwap registers");
        r
    }

    pub fn env(&self) -> &EntityEnv {
        &self.env
    }

    /// Register a class (`class X(Parent)` plus, when `placeable`,
    /// `api.register_entity(X, category)`). Its parent must be registered.
    pub fn register(&mut self, class: EntityClass) -> Result<Arc<ClassInfo>, ThingError> {
        let parent = match &class.parent {
            None if self.classes.is_empty() => None,
            None => return Err(ThingError::Register("only the root has no parent".into())),
            Some(p) => Some(
                self.get(p)
                    .ok_or_else(|| ThingError::Register(format!("unknown parent {p}")))?,
            ),
        };
        let token = class
            .map_type
            .clone()
            .or_else(|| {
                let mut c = parent.as_deref();
                while let Some(ci) = c {
                    if let Some(t) = &ci.class.map_type {
                        return Some(t.clone());
                    }
                    c = ci.parent.as_deref();
                }
                None
            })
            .unwrap_or_else(|| class.name.to_lowercase());
        let provisional = Arc::new(ClassInfo {
            class: class.clone(),
            parent: parent.clone(),
            token: token.clone(),
            defaults: Map::new(),
        });
        let mut probe_cx = EntityContext::deterministic();
        let mut probe_props = Map::new();
        probe_props.insert("name", "\0probe".into());
        probe_props.insert("id", "\0probe".into());
        let probe = self.run_init(
            &provisional,
            Value::Array(vec![0.0.into(), 0.0.into(), 0.0.into()]),
            probe_props,
            Vec::new(),
            None,
            false,
            &mut probe_cx,
        );
        let info = Arc::new(ClassInfo {
            class: class.clone(),
            parent,
            token,
            defaults: probe.props,
        });

        let idx = self.classes.len();
        self.classes.push(info.clone());
        self.by_name.insert(class.name.clone(), idx);
        if class.placeable {
            self.entity_types.retain(|n| n != &class.name);
            self.entity_types.push(class.name.clone());
        }
        if let Some(cat) = &class.category {
            match self.categories.iter_mut().find(|(c, _)| c == cat) {
                Some((_, names)) => {
                    if !names.contains(&class.name) {
                        names.push(class.name.clone());
                    }
                }
                None => self
                    .categories
                    .push((cat.clone(), vec![class.name.clone()])),
            }
        }
        self.rebuild_match_order();
        Ok(info)
    }

    fn rebuild_match_order(&mut self) {
        fn walk(r: &Registry, parent: &Arc<ClassInfo>, out: &mut Vec<usize>) {
            for (i, c) in r.classes.iter().enumerate() {
                if c.parent.as_ref().is_some_and(|p| Arc::ptr_eq(p, parent)) {
                    out.push(i);
                    walk(r, c, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(self, &self.classes[0].clone(), &mut out);
        self.match_order = out;
    }

    pub fn get(&self, name: &str) -> Option<Arc<ClassInfo>> {
        self.by_name.get(name).map(|&i| self.classes[i].clone())
    }

    /// Every registered class in registration order (the root first).
    pub fn classes(&self) -> impl Iterator<Item = &Arc<ClassInfo>> {
        self.classes.iter()
    }

    /// `ENTITY_TYPES` keys, in order.
    pub fn entity_types(&self) -> &[String] {
        &self.entity_types
    }

    /// `ENTITY_CATEGORIES`, in order.
    pub fn categories(&self) -> &[(String, Vec<String>)] {
        &self.categories
    }

    /// The class `from_dict` resolves `token` to (already normalised).
    pub fn resolve_token(&self, token: &str) -> Option<Arc<ClassInfo>> {
        self.match_order
            .iter()
            .map(|&i| &self.classes[i])
            .find(|c| c.token == token)
            .cloned()
    }

    /// `_class_defaults(cls)`.
    pub fn defaults(&self, name: &str) -> Option<&Map> {
        self.by_name.get(name).map(|&i| &self.classes[i].defaults)
    }

    /// `update_all_counters_from_entities`: names are every brush's and
    /// thing's `name`.
    pub fn update_counters<'a>(
        &self,
        namer: &mut Namer,
        names: impl IntoIterator<Item = &'a Value>,
    ) {
        namer.update_from_names(
            names,
            self.classes.iter().skip(1).map(|c| c.class.name.as_str()),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn run_init<'a>(
        &'a self,
        class: &Arc<ClassInfo>,
        pos: Value,
        props: Map,
        tuples: Vec<(String, Value, String)>,
        record: Option<Map>,
        adopted: bool,
        cx: &'a mut EntityContext,
    ) -> Ctor<'a> {
        let mut c = Ctor {
            class: class.clone(),
            level: class.clone(),
            pos,
            props,
            env: &self.env,
            cx,
            adopted,
            unresolved_record: record,
            runtime_data: None,
            tuples,
        };
        (class.class.init)(&mut c);
        c
    }

    fn finish(ctor: Ctor<'_>) -> (Thing, Option<Value>) {
        let Ctor {
            class,
            pos,
            mut props,
            unresolved_record,
            runtime_data,
            tuples,
            ..
        } = ctor;
        let raw_io = props.remove("_io_connections");
        (
            Thing {
                class,
                pos,
                properties: props,
                io_connections: Vec::new(),
                legacy_model: false,
                runtime_data,
                unresolved_record,
                tuples,
            },
            raw_io,
        )
    }

    fn build(
        &self,
        class: &Arc<ClassInfo>,
        pos: Value,
        props: Map,
        tuples: Vec<(String, Value, String)>,
        cx: &mut EntityContext,
    ) -> Result<(Thing, Option<Value>), ThingError> {
        let mut class = class.clone();
        let mut adopted = false;
        if let Some(adopt) = class.class.adopt {
            if let Some(other) = adopt(&props) {
                class = self
                    .get(other)
                    .ok_or_else(|| ThingError::UnknownClass(other.into()))?;
                adopted = true;
            }
        }
        let ctor = self.run_init(&class, pos, props, tuples, None, adopted, cx);
        Ok(Self::finish(ctor))
    }

    /// `cls(pos=pos, properties=properties)` for the class named `name`.
    pub fn construct(
        &self,
        name: &str,
        pos: Option<&Value>,
        properties: Option<Map>,
        cx: &mut EntityContext,
    ) -> Result<Thing, ThingError> {
        let class = self
            .get(name)
            .ok_or_else(|| ThingError::UnknownClass(name.into()))?;
        let pos = normalise_pos(pos)?;
        if class.class.name == crate::core_types::UNRESOLVED {
            return self.unresolved(&Map::new(), properties.unwrap_or_default(), Some(pos), cx);
        }
        let (thing, raw_io) =
            self.build(&class, pos, properties.unwrap_or_default(), Vec::new(), cx)?;
        check_raw_io(raw_io)?;
        Ok(thing)
    }

    fn unresolved(
        &self,
        record: &Map,
        props: Map,
        pos: Option<Value>,
        cx: &mut EntityContext,
    ) -> Result<Thing, ThingError> {
        let class = self
            .get(crate::core_types::UNRESOLVED)
            .ok_or_else(|| ThingError::UnknownClass(crate::core_types::UNRESOLVED.into()))?;
        let ctor = self.run_init(
            &class,
            pos.unwrap_or(Value::Null),
            props,
            Vec::new(),
            Some(record.clone()),
            false,
            cx,
        );
        let (thing, _raw) = Self::finish(ctor);
        match &thing.pos {
            Value::Array(items) if items.iter().all(|v| py_float(v).is_some()) => Ok(thing),
            other => Err(ThingError::BadPos(other.clone())),
        }
    }

    /// `Thing.from_dict(data)`: `Ok(None)` for a record with no type (skipped,
    /// not preserved); an [`UnresolvedThing`](crate::core_types::UNRESOLVED) for a
    /// type no registered class has.
    pub fn from_dict(
        &self,
        data: &Value,
        cx: &mut EntityContext,
    ) -> Result<Option<Thing>, ThingError> {
        let m = data.as_object().ok_or(ThingError::NotAnObject)?;
        let Some(thing_type) = m.get("type").filter(|t| t.truthy()) else {
            return Ok(None);
        };
        let Value::Str(ty) = thing_type else {
            return Err(ThingError::TypeNotString(thing_type.clone()));
        };
        let mut props = m
            .get("properties")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut token = ty.replace('_', "").to_lowercase();
        let legacy_model = token == "model";
        if legacy_model {
            props = legacy_model_properties(&props);
            token = "prop".into();
        }
        // A streaming switch saved by Python (`BigWorldSettings`) is this
        // engine's `BigWorld`: the record's type is migrated, in place.
        if token == crate::core_types::LEGACY_STREAMING_SWITCH_TOKEN {
            token = crate::core_types::STREAMING_SWITCH_TOKEN.into();
            if let Some(t) = props.get_mut("type") {
                *t = crate::core_types::STREAMING_SWITCH_TOKEN.into();
            }
        }
        token = crate::goals::from_tidy(token, &mut props);
        let matched = self.resolve_token(&token).or_else(|| {
            if ty == "thing" {
                Some(self.classes[0].clone())
            } else {
                None
            }
        });
        let Some(class) = matched else {
            return self.unresolved(m, Map::new(), None, cx).map(Some);
        };
        let (healed, tuples) = heal_legacy_strings_owned(&class.defaults, props);
        let pos = normalise_pos(m.get("pos"))?;
        let (mut thing, raw_io) = self.build(&class, pos, healed, tuples, cx)?;
        thing.legacy_model = legacy_model;
        match m.get("io_connections").filter(|v| v.truthy()) {
            Some(Value::Array(items)) => {
                thing.io_connections = items
                    .iter()
                    .enumerate()
                    .map(|(i, d)| {
                        OutputConnection::from_value(d).map_err(|e| ThingError::BadConnection(i, e))
                    })
                    .collect::<Result<_, _>>()?;
                if matches!(token.as_str(), "prop" | "propphysics") {
                    for c in &mut thing.io_connections {
                        // Python's Tidy called it so.
                        if c.output_name.eq_ignore_ascii_case("OnTidied") {
                            c.output_name = "OnPutAway".into();
                        }
                    }
                }
            }
            Some(other) => return Err(ThingError::BadIoList(other.clone())),
            None => check_raw_io(raw_io)?,
        }
        Ok(Some(thing))
    }
}

fn check_raw_io(raw: Option<Value>) -> Result<(), ThingError> {
    match raw {
        Some(v) if v.truthy() => Err(ThingError::RawIoConnections(v)),
        _ => Ok(()),
    }
}
