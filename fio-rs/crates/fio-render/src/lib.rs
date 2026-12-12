//! GPU-independent foundations for Fio's renderer contract.
//!
//! This crate currently contains typed render-table columns, stable string
//! interning, and Python-compatibility helpers used by table resolvers.
//! Renderer table publication and GPU backends remain separate integration
//! work.

pub mod column;
pub mod intern;
pub mod py;
pub mod transform;

pub use transform::TransformTable;
