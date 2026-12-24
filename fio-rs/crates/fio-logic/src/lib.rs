//! Fio's gameplay logic: LogicState values and stores, Entity I/O
//! (connections, dispatch, delays, the loop guard), the logic primitives
//! (relays, gates, timers, counters) and the trigger state machine.
//!
//! | Module | Python reference |
//! |---|---|
//! | [`values`] | `editor/state_values.py` |
//! | [`store`] | `editor/things.py` (`LogicState`), `plugins/api.py` (`GlobalStore`) |
//! | [`connection`] | `editor/io_system.py` (`OutputConnection`, helpers, revision) |
//! | [`registry`] | `editor/io_system.py` (`IO_REGISTRY`, `register_default_io`, audit) |
//! | [`manager`] | `editor/io_system.py` (`IOManager`) |
//! | [`handlers`] | `editor/io_handlers.py` |
//! | [`due`] | (Rust only: who waits, by when) |
//! | [`timing`] | `engine/logic_timing.py` |
//! | [`triggers`] | `engine/logic_triggers.py` |
//! | [`groups`] | `engine/io_groups.py` |
//! | [`index`] | `editor/io_system.py` (reverse index, validation) |
//!
//! The world is reached through [`IoHost`] (and [`TriggerHost`] for the
//! trigger runtime), which the simulation implements.

pub mod commands;
pub mod connection;
pub mod due;
pub mod groups;
pub mod handlers;
pub mod index;
pub mod manager;
pub mod pystr;
pub mod registry;
pub mod store;
pub mod timing;
mod trigger_table;
pub mod triggers;
pub mod values;

pub use connection::{
    bump_io_revision, io_revision, AuthoredFields, ConnectionError, OutputConnection, VALUE_TOKEN,
};
pub use connection::{player_word, ACTIVATOR_TOKEN, PLAYER_TOKEN};
pub use handlers::{
    register_all_input_handlers, register_plugin_input_handlers, report_state_write,
};
pub use manager::{
    authored_flag, entity_type_for_io, io_enabled, manager_entity_type, set_authored_flag,
    EntityKind, EntityRef, ForeignOutput, Handler, HostEvent, HostInput, IoHost, IoManager,
    PendingEvent, MAX_CHAIN_DEPTH,
};
pub use registry::{io_type, IoAudit, IoDef, IoRegistry, GENERIC_INPUTS};
pub use store::{GlobalStore, LogicStateMut, StoreRegistry, WriteResult};
pub use timing::{LogicTiming, TimerState};
pub use triggers::{
    ActorCategory, Contact, PlayerView, Reach, TriggerEvent, TriggerHost, TriggerKey,
    TriggerRuntime,
};
pub use values::{Num, StateMap, StateValue};
