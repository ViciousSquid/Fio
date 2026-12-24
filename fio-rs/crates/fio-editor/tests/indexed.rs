//! The bounds index and compact undo are optimisations: their results must
//! equal the brute-force paths exactly, before and after edits.

use fio_editor::bounds::BoundsIndex;
use fio_editor::{pick, Arrow, Editor, Mods, Tool, ViewKind};
use fio_entities::EntityContext;
use fio_math::DVec3;

fn editor(map: &str) -> Editor {
    let path = format!("{}/../../../maps/{map}", env!("CARGO_MANIFEST_DIR"));
    Editor::open(
        &path,
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
    )
    .expect("open")
}

/// xorshift, deterministic.
struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn world_extent(ed: &Editor) -> ([f64; 3], [f64; 3]) {
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for rec in &ed.world.brushes.records {
        let (a, b) = pick::brush_bounds(rec);
        for k in 0..3 {
            if a[k].is_finite() && b[k].is_finite() {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(b[k]);
            }
        }
    }
    (lo, hi)
}

fn check(ed: &mut Editor, rng: &mut Rng, n: usize) {
    let mut idx = BoundsIndex::new();
    idx.refresh(&mut ed.world);
    ed.refresh_bounds();
    let (lo, hi) = world_extent(ed);
    let at = |rng: &mut Rng, k: usize| lo[k] - 64.0 + rng.f() * (hi[k] - lo[k] + 128.0);
    for _ in 0..n {
        for view in ViewKind::ALL {
            let (i1, i2) = view.axes();
            let p = [at(rng, i1), at(rng, i2)];
            let tol = 1.0 + rng.f() * 40.0;
            assert_eq!(
                pick::candidates_2d(&ed.world, &ed.shapes, view, p, tol),
                pick::candidates_2d_indexed(
                    &ed.world,
                    &ed.shapes,
                    &mut ed.bounds,
                    view,
                    p,
                    tol,
                    |_| false
                ),
                "candidates {view:?} {p:?}"
            );
            let q = [at(rng, i1), at(rng, i2)];
            for enclosed in [false, true] {
                assert_eq!(
                    pick::objects_in_rect(&ed.world, view, p, q, enclosed),
                    pick::objects_in_rect_indexed(
                        &ed.world,
                        &mut idx,
                        view,
                        p,
                        q,
                        enclosed,
                        |_| false
                    ),
                    "rect {view:?} {p:?} {q:?} {enclosed}"
                );
            }
        }
        let o = DVec3::new(at(rng, 0), at(rng, 1), at(rng, 2));
        let t = DVec3::new(at(rng, 0), at(rng, 1), at(rng, 2));
        let d = t - o;
        assert_eq!(
            pick::pick_ray(&ed.world, o, d, |_| false),
            pick::pick_ray_indexed(&ed.world, &mut ed.bounds, o, d, |_| false),
            "ray {o:?} {d:?}"
        );
        // The surface a ray meets: across the map, along an axis, from far
        // out and away from it, and past a corner of a cell.
        let axis =
            |k: usize| DVec3::from_array(std::array::from_fn(|i| f64::from(u8::from(i == k))));
        let corner = DVec3::new(
            (o.x / 512.0).round() * 512.0,
            o.y,
            (o.z / 512.0).round() * 512.0,
        );
        let rays = [
            (o, d),
            (o, d / d.length()),
            (o, axis(0)),
            (o, axis(1)),
            (o, -axis(1)),
            (o, -axis(2)),
            (corner, DVec3::new(1.0, 0.0, 1.0)),
            (corner, -axis(0)),
            (corner, -axis(1)),
            (o - d * 9.0, d),
            (o + d * 9.0, d),
            (o, d * 1e-3 - axis(1) * 100.0),
        ];
        let skip = |r: fio_world::ObjectRef| matches!(r, fio_world::ObjectRef::Brush(h) if h.slot % 5 == 0);
        for (o, d) in rays {
            assert_eq!(
                fio_editor::decal_edit::brush_surface(&ed.world, o, d, skip),
                fio_editor::decal_edit::brush_surface_indexed(&ed.world, &mut idx, o, d, skip),
                "surface {o:?} {d:?}"
            );
            assert_eq!(
                pick::pick_face(&ed.world, o, d, skip),
                pick::pick_face_indexed(&ed.world, &mut idx, o, d, skip),
                "face {o:?} {d:?}"
            );
        }
    }
}

#[test]
fn indexed_picking_equals_brute_force() {
    for map in [
        "Office_Floor.json",
        "conference_room.json",
        "Angled_Brush_Test.json",
        "Simple_Map_Test.json",
    ] {
        let mut ed = editor(map);
        let mut rng = Rng(0x9E3779B97F4A7C15);
        check(&mut ed, &mut rng, 40);
        // Models decoded: an entity is hit over all its model covers.
        for p in &ed.world.things.props {
            let Some(path) = p.get("model_path").and_then(|v| v.as_str()) else {
                continue;
            };
            let points = (0..5).map(|_| [0; 3].map(|_| (rng.f() * 300.0 - 90.0) as f32));
            let shape = fio_editor::marks::ModelShape {
                points: points.collect(),
            };
            ed.shapes
                .models
                .insert(path.into(), Some(std::sync::Arc::new(shape)));
        }
        ed.shapes.version += 1;
        check(&mut ed, &mut rng, 40);
        // Edit: draw, nudge, delete, undo, redo; the index follows.
        ed.press_2d(
            ViewKind::Top,
            Tool::Brush,
            [100.0, 100.0],
            Mods::default(),
            1.0,
        );
        ed.move_2d([260.0, 300.0]);
        assert!(ed.release_2d(Mods::default(), 1.0));
        for _ in 0..3 {
            ed.nudge(ViewKind::Front, Arrow::Up, false);
        }
        check(&mut ed, &mut rng, 10);
        let first = ed.world.brushes.handle(0);
        ed.set_selection([fio_world::ObjectRef::Brush(first)]);
        ed.delete_selection();
        check(&mut ed, &mut rng, 10);
        assert!(ed.undo() && ed.undo());
        check(&mut ed, &mut rng, 10);
        assert!(ed.redo());
        check(&mut ed, &mut rng, 10);
    }
}

#[test]
fn undo_keeps_only_changed_fields() {
    let mut ed = editor("Office_Floor.json");
    // A drag of one brush: one step whose payload is the pos change only.
    let row = (0..ed.world.brushes.len())
        .find(|&r| !ed.is_locked(fio_world::ObjectRef::Brush(ed.world.brushes.handle(r))))
        .expect("an unlocked brush");
    let h = ed.world.brushes.handle(row);
    let (lo, hi) = pick::brush_bounds(&ed.world.brushes.records[row]);
    let c = [(lo[0] + hi[0]) / 2.0, (lo[2] + hi[2]) / 2.0];
    ed.set_selection([fio_world::ObjectRef::Brush(h)]);
    assert!(ed.drag_begin(ViewKind::Top, fio_world::ObjectRef::Brush(h), c));
    for i in 1..30 {
        ed.drag_to([c[0] + i as f64 * 8.0, c[1]]);
    }
    ed.drag_end();
    let before = fio_json::dumps_compact(&ed.level_data());
    let step_weight: usize = ed
        .history
        .undo_steps()
        .last()
        .unwrap()
        .changes
        .iter()
        .map(|c| c.weight())
        .sum();
    let rec_len = fio_json::dumps_compact(&fio_json::Value::Object(
        ed.world.brushes.records[row].clone(),
    ))
    .len();
    assert!(
        step_weight < 64 && step_weight < rec_len,
        "step {step_weight} vs record {rec_len}"
    );
    // Exact round trip.
    assert!(ed.undo());
    assert!(ed.redo());
    assert_eq!(fio_json::dumps_compact(&ed.level_data()), before);
}
