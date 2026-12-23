//! Curves in the views: the surface, its 2D wire and its shadow, the seams
//! of curves that touch, and picking.

use fio_app::mapview::Vertex;
use fio_app::scene::Scene;
use fio_editor::{Command, CurveCommand, Editor, ViewKind};
use fio_entities::EntityContext;
use fio_geometry::patch_mesh::{mesh_of, wire_grid};
use fio_math::DVec3;
use fio_world::{Handle, ObjectRef};

fn editor() -> Editor {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../maps/Portal_Test.json");
    let mut ed = Editor::open(path, fio_editor::default_registry(None), EntityContext::deterministic()).expect("open");
    let all: Vec<_> = (0..ed.world.brushes.len()).map(|r| ObjectRef::Brush(ed.world.brushes.handle(r))).collect();
    ed.apply(&Command::Select(all));
    ed.apply(&Command::Delete);
    assert_eq!(ed.world.brushes.len(), 0);
    ed
}

fn curve(ed: &mut Editor, kind: &str, at: [f64; 3]) -> Handle {
    ed.apply(&Command::Select(Vec::new()));
    ed.apply(&Command::Curve(CurveCommand::Create { kind: kind.into(), grid: (3, 3), at }));
    let ObjectRef::Brush(h) = ed.selection[0] else { panic!("a curve") };
    h
}

/// The triangles of the scene's brushes.
fn tris(s: &Scene) -> Vec<[Vertex; 3]> {
    s.triangles().iter().copied().collect()
}

#[test]
fn a_curve_draws_its_surface_its_wire_and_its_shadow() {
    let mut ed = editor();
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    let (before, lines) = (tris(&s).len(), s.view_2d(0).1.len());
    let h = curve(&mut ed, "cylinder", [0.0, 64.0, 0.0]);
    ed.apply(&Command::Select(Vec::new()));
    assert!(s.sync(&mut ed.world, &ed.selection));
    assert_eq!(s.rebuilt_last, 1);
    let rec = ed.world.brushes.record(h).unwrap().clone();
    let m = mesh_of(&rec).unwrap();
    assert_eq!(tris(&s).len() - before, m.triangle_count());
    let (rows, cols, _) = wire_grid(&rec).unwrap();
    let (.., after) = s.view_2d(0);
    let drawn = after.len() - lines;
    // Seen from above, the lines up a cylinder are points: not drawn.
    assert_eq!(drawn, rows * (cols - 1));
    assert_eq!(s.shadow_casters().map(|c| c.0).collect::<Vec<_>>(), [h.slot]);
    // No change: nothing made again.
    assert!(!s.sync(&mut ed.world, &ed.selection));
}

#[test]
fn curves_that_touch_share_their_edge_and_only_they_are_made_again() {
    let mut ed = editor();
    let low = curve(&mut ed, "cylinder", [0.0, 64.0, 0.0]);
    let size = wire_grid(ed.world.brushes.record(low).unwrap()).unwrap().2;
    let tall = size.iter().fold(f64::MIN, |m, p| m.max(p.y)) - size.iter().fold(f64::MAX, |m, p| m.min(p.y));
    let high = curve(&mut ed, "cylinder", [0.0, 64.0 + tall, 0.0]);
    curve(&mut ed, "bevel", [4096.0, 64.0, 0.0]);
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.seams.len(), 3);
    let alone = tris(&s).len();
    // The lower one finer: the upper one takes its ring, the bevel nothing.
    ed.apply(&Command::Curve(CurveCommand::Subdivisions { curve: low, sub: [24, 1] }));
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.rebuilt_last, 2);
    assert!(s.seams.get(high.slot).is_some());
    let joined = tris(&s);
    assert!(joined.len() > alone);
    // Every vertex of the shared ring is in both.
    let y = 64.0 + tall as f32;
    let mut ring = std::collections::BTreeMap::<[u32; 3], [bool; 2]>::new();
    for t in &joined {
        let up = usize::from(t.iter().any(|v| v[1] > y + 1.0));
        for v in t.iter().filter(|v| v[1] == y && v[0] < 2048.0) {
            ring.entry([v[0].to_bits(), v[1].to_bits(), v[2].to_bits()]).or_default()[up] = true;
        }
    }
    assert!(ring.len() >= 4 * 24, "{}", ring.len());
    assert!(ring.values().all(|b| *b == [true, true]), "a crack in the ring");
    // As a build from nothing.
    let mut fresh = Scene::new();
    fresh.sync(&mut ed.world, &ed.selection);
    let bits = |s: &Scene| {
        let mut v: Vec<Vec<u32>> = tris(s).iter().map(|t| t.iter().flatten().map(|f| f.to_bits()).collect()).collect();
        v.sort();
        v
    };
    assert!(bits(&s) == bits(&fresh));
}

#[test]
fn a_ray_hits_the_surface_and_not_the_box() {
    let mut ed = editor();
    let h = curve(&mut ed, "arch", [0.0, 64.0, 0.0]);
    let (rows, cols, p) = wire_grid(ed.world.brushes.record(h).unwrap()).unwrap();
    // At the surface's own middle, from well in front of it.
    let on = p[(rows / 2) * cols + cols / 2];
    let from = on + DVec3::new(0.0, 2000.0, 0.0);
    let hit = fio_editor::pick::pick_face(&ed.world, from, DVec3::new(0.0, -1.0, 0.0), |_| false);
    assert_eq!(hit.map(|x| x.0), Some(h));
    // Through its opening: the middle of its box, seen from the front.
    let lo = p.iter().fold(DVec3::new(f64::MAX, f64::MAX, f64::MAX), |m, q| DVec3::new(m.x.min(q.x), m.y.min(q.y), m.z.min(q.z)));
    let hi = p.iter().fold(DVec3::new(f64::MIN, f64::MIN, f64::MIN), |m, q| DVec3::new(m.x.max(q.x), m.y.max(q.y), m.z.max(q.z)));
    let mid = (lo + hi) * 0.5 - DVec3::new(0.0, (hi.y - lo.y) * 0.25, 0.0);
    let ways = [DVec3::new(0.0, 0.0, 1.0), DVec3::new(1.0, 0.0, 0.0)];
    assert!(
        ways.iter().any(|d| fio_editor::pick::pick_face(&ed.world, mid - *d * 2000.0, *d, |_| false).is_none()),
        "the opening is open"
    );
}

#[test]
fn the_2d_menu_tells_a_curve_from_a_brush() {
    let mut ed = editor();
    let h = curve(&mut ed, "bevel", [0.0, 64.0, 0.0]);
    let (_, _, p) = wire_grid(ed.world.brushes.record(h).unwrap()).unwrap();
    let on = p[p.len() / 2];
    let t = ed.convert_targets(ViewKind::Top, [on.x, on.z], 1.0);
    assert_eq!((t.curve, t.brush, t.gravity.is_empty()), (Some(h), None, true));
    ed.apply(&Command::Select(Vec::new()));
    let t = ed.convert_targets(ViewKind::Top, [on.x, on.z], 1.0);
    assert_eq!((t.curve, t.brush), (None, None));
}

/// A floor made after the selected brush, and under it in the view, does not
/// take its menu (the cylinder, bevel and mesh buttons).
#[test]
fn a_later_floor_does_not_hide_a_selected_brushs_menu() {
    let doc = r#"{"version":5,"brushes":[{"pos":[0,64,0],"size":[128,128,128]},{"pos":[0,-8,0],"size":[1024,16,1024]}],"things":[]}"#;
    let mut ed = Editor::load_doc(
        &fio_json::parse(doc).unwrap(),
        fio_editor::default_registry(None),
        fio_entities::EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let (block, floor) = (ed.world.brushes.handle(0), ed.world.brushes.handle(1));
    for (chosen, at, want) in [(block, 0.0, Some(block)), (floor, 0.0, Some(floor)), (block, 300.0, None)] {
        ed.apply(&Command::Select(vec![fio_world::ObjectRef::Brush(chosen)]));
        assert_eq!(ed.convert_targets(ViewKind::Top, [at, at], 1.0).brush, want);
    }
}
