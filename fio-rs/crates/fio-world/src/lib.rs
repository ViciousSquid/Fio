//! The live Fio world.
//!
//! One world, three users: the editor mutates it, the simulation ticks it, the
//! renderer reads tables published from it. This crate owns the storage and
//! the rules for changing it; it knows nothing about Qt, GL or the tick order.
//!
//! Modules land incrementally:
//! * [`reach`] — how far from the origin an object may be.
//! * [`spatial`] — the 512-unit cell convention and `CellIndex`.
//! * [`journal`] — change tracking consumers drain.
//! * [`slots`] — stable handles over densely packed SoA rows.

pub mod change_log;
pub mod fasthash;
pub mod ids;
pub mod journal;
pub mod load;
pub mod reach;
pub mod slots;
pub mod spatial;
pub mod store;
pub mod world;

pub use slots::{Handle, Slots};
pub use world::{saved_brush, Mode, ObjectRef, World};
