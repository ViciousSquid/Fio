//! The incremental scene cache must always equal a from-scratch build, and
//! must rebuild only the brushes an edit touched.

use fio_app::mapview::build_mesh;
use fio_app::scene::Scene;
use fio_editor::{Arrow, Editor, Mods, Tool, ViewKind};
use fio_entities::EntityContext;

fn editor(map: &str) -> Editor {
    let path = format!("{}/../../../maps/{map}", env!("CARGO_MANIFEST_DIR"));
    Editor::open(&path, fio_editor::default_registry(None), EntityContext::deterministic()).expect("open")
}

fn fresh(ed: &Editor) -> (usize, usize) {
    let mut s = Scene::new();
    s.sync(&ed.world, &ed.selection);
    let m = s.mesh.as_ref().unwrap();
    (m.vertices.len(), m.indices.len())
}

fn same_as_fresh(s: &Scene, ed: &Editor) {
    let mut f = Scene::new();
    f.sync(&ed.world, &ed.selection);
    let (a, b) = (s.mesh.as_ref().unwrap(), f.mesh.as_ref().unwrap());
    assert_eq!(a.vertices, b.vertices);
    assert_eq!(a.indices, b.indices);
}

#[test]
fn incremental_scene_matches_full_build() {
    let mut ed = editor("Office_Floor.json");
    let mut s = Scene::new();
    assert!(s.sync(&ed.world, &ed.selection));
    let n = ed.world.brushes.len();
    assert_eq!(s.rebuilt_last, n);
    // Brush part equals the viewer's whole-map mesh; things add 24 verts each.
    let full = build_mesh(&ed.world);
    let m = s.mesh.as_ref().unwrap();
    assert_eq!(m.vertices.len(), full.vertices.len() + 24 * ed.world.things.len());
    assert_eq!(&m.vertices[..full.vertices.len()], &full.vertices[..]);

    // No change: nothing rebuilt, no upload.
    assert!(!s.sync(&ed.world, &ed.selection));
    assert_eq!(s.rebuilt_last, 0);

    // Draw a brush: exactly one rebuilt.
    ed.press_2d(ViewKind::Top, Tool::Brush, [5000.0, 5000.0], Mods::default(), 1.0);
    ed.move_2d([5100.0, 5100.0]);
    assert!(ed.release_2d(Mods::default(), 1.0));
    assert!(s.sync(&ed.world, &ed.selection));
    assert_eq!(s.rebuilt_last, 1);
    same_as_fresh(&s, &ed);

    // Nudge the selected new brush: one rebuilt.
    assert!(ed.nudge(ViewKind::Top, Arrow::Right, false));
    s.sync(&ed.world, &ed.selection);
    assert_eq!(s.rebuilt_last, 1);
    same_as_fresh(&s, &ed);

    // Selection change alone: re-assembled, nothing rebuilt.
    ed.set_selection([]);
    assert!(s.sync(&ed.world, &ed.selection));
    assert_eq!(s.rebuilt_last, 0);
    same_as_fresh(&s, &ed);

    // Undo twice (nudge, draw): back to the loaded map.
    assert!(ed.undo() && ed.undo());
    s.sync(&ed.world, &ed.selection);
    same_as_fresh(&s, &ed);
    assert_eq!(ed.world.brushes.len(), n);
    assert_eq!(fresh(&ed).0, m_len(&full, &ed));

    // Redo the draw: the brush's geometry comes back.
    assert!(ed.redo());
    s.sync(&ed.world, &ed.selection);
    same_as_fresh(&s, &ed);
}

fn m_len(full: &fio_app::mapview::Mesh, ed: &Editor) -> usize {
    full.vertices.len() + 24 * ed.world.things.len()
}

#[test]
fn bounds_follow_moves() {
    let mut ed = editor("Simple_Map_Test.json");
    let mut s = Scene::new();
    s.sync(&ed.world, &ed.selection);
    let h = ed.world.brushes.handle(0);
    let (lo, _) = s.brush_bounds(h).unwrap();
    let x0 = ed.world.brushes.pos[0].x;
    ed.set_selection([fio_world::ObjectRef::Brush(h)]);
    assert!(ed.nudge(ViewKind::Top, Arrow::Right, false));
    s.sync(&ed.world, &ed.selection);
    let (lo2, _) = s.brush_bounds(h).unwrap();
    let dx = ed.world.brushes.pos[0].x - x0;
    assert!(dx > 0.0);
    assert!((lo2[0] - lo[0] - dx).abs() < 1e-9, "{lo:?} -> {lo2:?} (dx {dx})");
}
