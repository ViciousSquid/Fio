//! Fio's entity ("Thing") type system, with load/save parity with
//! `editor/things.py`, `engine/prop_entity.py` and `engine/effect_entity.py`.
//!
//! * [`Registry`] holds one [`EntityClass`] descriptor per type: its name
//!   (the naming-counter key), its map type token, its base class, an
//!   `__init__` function pointer (ported statement by statement so property
//!   insertion order — the saved key order — matches), optional
//!   `__new__`/`duplicate`/`to_dict` hooks, and its `ENTITY_TYPES` /
//!   `ENTITY_CATEGORIES` listing. Its probe defaults (`_class_defaults`) are
//!   computed at registration. Plugins register further classes at runtime
//!   ([`EntityClass::declarative`] covers the usual plugin shape).
//! * [`Registry::from_dict`] is `Thing.from_dict`; [`Thing::to_dict`] is
//!   `to_dict`; [`Thing::duplicate`] is `duplicate`.
//! * [`EntityContext`] is what a world owns: naming counters ([`Namer`]), the
//!   id source ([`IdGen`]) and the LogicState store registry.
//!
//! Not here (world-level load passes that run after `from_dict` in
//! `EditorState.load_from_data`): id de-duplication, portal-group
//! normalisation, PlayerStart primary settling and item-definition sync.

pub mod class;
#[path = "core.rs"]
pub mod core_types;
pub mod dice;
pub mod effect;
pub mod env;
pub mod goals;
pub mod icon;
pub mod io;
pub mod literal;
pub mod naming;
pub mod prop;
pub mod pyval;
pub mod swap;
pub mod thing;

pub use class::{
    declarative_init, heal_legacy_strings, legacy_model_properties, normalise_pos, ClassInfo, Ctor,
    EntityClass, EntityContext, Registry, ThingError,
};
pub use env::EntityEnv;
/// The LogicState store registry is `fio_logic`'s.
pub use fio_logic::StoreRegistry;
pub use io::{retarget_legacy_model_inputs, LegacyModelTargets, OutputConnection};
pub use literal::{literal_eval, Lit};
pub use naming::{IdGen, Namer, RandomIds, SequentialIds};
pub use thing::Thing;
