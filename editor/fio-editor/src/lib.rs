//! fio-editor: the editor's model, GPU- and UI-free.
//!
//! `Editor` owns the one authoritative `fio_world::World` and everything the
//! Python keeps beside it (`editor/editor_state.py::EditorState`, the parts
//! of `main_window.py` / `view_2d.py` that change the scene): selection,
//! undo/redo, grid, clipboard, entity naming. The app draws it and feeds it
//! input; Play (`fio_sim::session::PlaySession`) runs on the same world.
//!
//! Behavioural reference: the Python editor, driven headless by
//! `diff/python/emit_editor_fixtures.py`; `tests/editor_fixtures.rs` replays
//! the same gestures here and compares the saved map.

pub mod area;
pub mod arrange;
pub mod bot_links;
pub mod bounds;
pub mod clip;
pub mod collision_edit;
pub mod command;
pub mod component;
pub mod convert;
pub mod curve_bend;
pub mod curves;
pub mod csg;
pub mod flames;
pub mod decal_edit;
pub mod delta;
pub mod editor;
pub mod face_texture;
pub mod gesture;
pub mod gizmo;
pub mod grid;
pub mod gui_edit;
pub mod handles;
pub mod history;
pub use fio_world::ids;
pub mod io_edit;
pub mod level_delta;
pub mod link;
pub mod make;
pub mod marks;
pub mod navigation;
pub mod paths;
pub mod pick;
pub mod placement;
pub mod pynum;
pub mod rotate;
pub mod temporary;
pub mod texture_lock;

pub use component::{ComponentMode, ComponentRef};
pub use command::{Command, NewEntity, Outcome};
pub use curve_bend::{BendCommand, BendPart, BendSettings};
pub use curves::{CurveCommand, PointCommand};
pub use editor::{
    sky_cycle_value, Arrow, Clip, Editor, EditorError, HD_KEYS, PLACEABLE, SKY_CYCLE,
};
pub use gesture::{Gesture2D, Mods, Pressed, Tool};
pub use grid::{Grid, ViewKind};

/// The registry every editor uses: core classes plus the shipped plugins'
/// (the Python editor always has the plugins loaded).
pub fn default_registry(project_root: Option<&std::path::Path>) -> fio_entities::Registry {
    let env = match project_root {
        Some(root) => fio_entities::EntityEnv::from_project_root(root),
        None => fio_entities::EntityEnv::default(),
    };
    let mut reg = fio_entities::Registry::core(env);
    fio_entities::plugins::register_shipped_plugins(&mut reg).expect("shipped plugins register");
    reg
}
