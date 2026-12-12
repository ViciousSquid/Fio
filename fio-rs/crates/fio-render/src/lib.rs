//! GPU-independent foundations for Fio's renderer contract.
//!
//! This crate currently contains typed render-table columns, stable string
//! interning, and Python-compatibility helpers used by table resolvers.
//! The transform-column projection is available for mover/door publication;
//! complete material/entity table resolution and GPU backends remain separate.

pub mod column;
pub mod intern;
pub mod py;
pub mod transform;

pub use transform::TransformTable;
