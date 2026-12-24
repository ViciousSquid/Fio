//! The grid filed from kept per-brush data (`fio_physics::grid_prep`) is
//! the grid filed from the records: on shipped maps, after many random
//! edits of every kind, kept across grids and handed between them as the
//! editor and Play do.

use std::path::{Path, PathBuf};

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::SeqUuids;
use fio_geometry::GeoCache;
use fio_json::{Map, Value};
use fio_physics::grid_prep::BrushPrep;
use fio_physics::{GridOptions, SpatialGrid, Still};
use fio_world::{Handle, World};

fn maps_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps")
}

fn load(name: &str) -> World {
    let mut r = Registry::core(EntityEnv::default());
    fio_entities::plugins::register_shipped_plugins(&mut r).unwrap();
    let doc = fio_json::parse_bytes(&fio_format::pack_maps::read(&maps_dir().join(name)).unwrap())
        .unwrap();
    let mut cx = EntityContext::deterministic();
    let mut ids = SeqUuids { next: 0 };
    fio_world::load::load_map(&doc, &r, &mut cx, &mut ids, || "2026-01-01T00:00:00".into())
        .unwrap()
        .0
}

/// A fixed-seed generator (the edits are the same every run).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn unit(&mut self) -> f64 {
        (self.next() % 2001) as f64 / 1000.0 - 1.0
    }
}

fn vec3(v: [f64; 3]) -> Value {
    Value::Array(v.iter().map(|&x| Value::Float(x)).collect())
}

fn some_brush(w: &World, rng: &mut Lcg) -> Option<Handle> {
    (!w.brushes.is_empty()).then(|| w.brushes.handle(rng.below(w.brushes.len())))
}

/// One random edit, of any kind the editor or Play makes.
fn edit(w: &mut World, rng: &mut Lcg) {
    let Some(h) = some_brush(w, rng) else { return };
    let rec = w.brushes.record(h).unwrap().clone();
    let flag = |k: &str| rec.get(k).is_some_and(Value::truthy);
    match rng.below(16) {
        0 => {
            let p = rec.get("pos").and_then(Value::as_vec3).unwrap_or([0.0; 3]);
            w.set_brush_field(
                h,
                "pos",
                vec3([
                    p[0] + 600.0 * rng.unit(),
                    p[1] + 40.0 * rng.unit(),
                    p[2] + 600.0 * rng.unit(),
                ]),
            );
        }
        1 => {
            let s = rec
                .get("size")
                .and_then(Value::as_vec3)
                .unwrap_or([64.0; 3]);
            w.set_brush_field(
                h,
                "size",
                vec3(s.map(|v| (v * (1.0 + 0.5 * rng.unit())).abs().max(1.0))),
            );
        }
        2 => {
            w.set_brush_field(h, "hidden", Value::Bool(!flag("hidden")));
        }
        3 => {
            w.set_brush_field(h, "is_water", Value::Bool(!flag("is_water")));
        }
        4 => {
            w.set_brush_field(h, "is_trigger", Value::Bool(!flag("is_trigger")));
        }
        5 => {
            w.set_brush_field(h, "disabled", Value::Bool(!flag("disabled")));
        }
        6 => {
            w.set_brush_field(h, "is_physics", Value::Bool(!flag("is_physics")));
        }
        7 => {
            w.set_brush_field(h, "is_door", Value::Bool(!flag("is_door")));
        }
        8 => {
            w.set_brush_field(h, "_passes_through", Value::Bool(!flag("_passes_through")));
        }
        9 => {
            // A copy elsewhere (the editor's duplicate, a plugin's spawn).
            let mut copy = rec.clone();
            copy.remove("id");
            w.add_brush(copy);
        }
        10 => {
            w.remove_brush(h);
        }
        11 => {
            let at = rng.below(w.brushes.len() + 1);
            let mut copy = rec.clone();
            copy.remove("id");
            w.insert_brush_at(at, copy);
        }
        12 => {
            // Undo's whole-record replacement, by another brush's record.
            if let Some(other) = some_brush(w, rng) {
                let mut r = w.brushes.record(other).unwrap().clone();
                r.remove("id");
                w.replace_brush_record(h, r);
            }
        }
        13 => {
            // An I/O write through the record itself, then committed.
            if let Some(r) = w.brush_record_mut(h) {
                r.insert("is_fog", Value::Bool(!flag("is_fog")));
            }
            w.commit_brush(h, fio_world::journal::STATE);
        }
        14 => {
            let mut t = Map::new();
            t.insert(
                "top",
                Value::Str(if rng.below(2) == 0 {
                    "Water_Blue".into()
                } else {
                    "brick".into()
                }),
            );
            w.set_brush_field(h, "textures", Value::Object(t));
        }
        _ => {
            w.set_brush_field(
                h,
                "is_gravity_volume",
                Value::Bool(!flag("is_gravity_volume")),
            );
        }
    }
}

/// A grid filed from the records alone.
fn fresh(w: &mut World, opts: GridOptions, bodies: &[Handle]) -> SpatialGrid {
    let mut g = SpatialGrid::with_options(opts);
    g.set_physics_bodies(bodies.iter().copied());
    g.populate(w, &Still, &GeoCache::new());
    g.bake_angled(w, &GeoCache::new());
    g
}

fn assert_same(kept: &SpatialGrid, fresh: &SpatialGrid, what: &str) {
    for ((k, a), (_, b)) in kept.filing_dump().iter().zip(fresh.filing_dump().iter()) {
        assert!(
            a == b,
            "{what}: `{k}` differs\nkept:  {}\nfresh: {}",
            &a[..a.len().min(600)],
            &b[..b.len().min(600)]
        );
    }
}

fn edits_keep_the_grid(map: &str, rounds: usize, per_round: usize, seed: u64) {
    let mut w = load(map);
    let mut rng = Lcg(seed);
    let solver = GeoCache::new();
    // The editor's prep, handed to a "Play" grid and back each round.
    let mut prep = BrushPrep::new();
    prep.refresh(&mut w);
    // One grid kept across rounds (Play's: populations from `sync`).
    let mut kept = SpatialGrid::new();
    kept.adopt_prep(BrushPrep::new());
    for round in 0..rounds {
        for _ in 0..per_round {
            edit(&mut w, &mut rng);
        }
        // The kept grid, repopulated from its own prep.
        kept.populate(&mut w, &Still, &solver);
        kept.bake_angled(&w, &solver);
        assert_same(
            &kept,
            &fresh(&mut w, GridOptions::default(), &[]),
            &format!("{map} round {round} (kept grid)"),
        );
        // F5: a new grid from the editor's prep, physics bodies out.
        let opts = GridOptions {
            physics_bodies: round % 2 == 0,
            ..GridOptions::default()
        };
        let bodies: Vec<Handle> = (0..w.brushes.len())
            .filter(|&r| {
                w.brushes.records[r]
                    .get("is_physics")
                    .is_some_and(Value::truthy)
            })
            .map(|r| w.brushes.handle(r))
            .collect();
        let mut play = SpatialGrid::with_options(opts);
        play.adopt_prep(std::mem::take(&mut prep));
        play.set_physics_bodies(bodies.iter().copied());
        play.populate(&mut w, &Still, &solver);
        play.bake_angled(&w, &solver);
        assert_same(
            &play,
            &fresh(&mut w, opts, &bodies),
            &format!("{map} round {round} (F5 grid)"),
        );
        // Play writes, then Stop hands the prep back.
        for _ in 0..3 {
            edit(&mut w, &mut rng);
        }
        prep = play.take_prep().unwrap();
        prep.refresh(&mut w);
    }
}

#[test]
fn kept_filing_equals_fresh_filing_after_random_edits() {
    for (i, map) in [
        "Office_1970s.json",
        "Angled_Brush_Test.json",
        "Elevator_Test.json",
        "gravity_test.json",
        "Lift_1970s_Test.json",
        "_SHOWCASE.json",
        "physics_test.json",
    ]
    .iter()
    .enumerate()
    {
        let rounds = if *map == "Office_1970s.json" { 6 } else { 25 };
        edits_keep_the_grid(map, rounds, 12, 0x5eed + i as u64);
    }
}

#[test]
fn only_changed_brushes_are_worked_out_again() {
    let mut w = load("Office_1970s.json");
    let mut prep = BrushPrep::new();
    prep.refresh(&mut w);
    let first = prep.made;
    assert_eq!(first as usize, w.brushes.len());
    prep.refresh(&mut w);
    assert_eq!(prep.made, first, "nothing changed: nothing worked out");
    let h = w.brushes.handle(10);
    w.set_brush_field(h, "hidden", Value::Bool(true));
    let other = w.brushes.handle(20);
    w.remove_brush(other);
    prep.refresh(&mut w);
    assert_eq!(
        prep.made,
        first + 1,
        "one edited, one removed: one worked out"
    );
    assert!(prep.is_current(&w));
    w.set_brush_field(h, "hidden", Value::Bool(false));
    assert!(!prep.is_current(&w), "a write since the refresh");
}

#[test]
fn a_prep_moved_to_another_world_starts_over() {
    let mut a = load("Lift_1970s_Test.json");
    let mut b = load("Elevator_Test.json");
    let mut prep = BrushPrep::new();
    prep.refresh(&mut a);
    let made = prep.made;
    prep.refresh(&mut b);
    assert_eq!(prep.made, made + b.brushes.len() as u64);
    assert!(prep.is_current(&b) && !prep.is_current(&a));
    let mut g = SpatialGrid::new();
    g.adopt_prep(prep);
    g.populate(&mut b, &Still, &GeoCache::new());
    g.bake_angled(&b, &GeoCache::new());
    assert_same(
        &g,
        &fresh(&mut b, GridOptions::default(), &[]),
        "another world",
    );
}

/// A few brushes changed in Play are put in their places, and the grid is
/// what filing every brush again gives. (Debug builds check that of every
/// one; this does in any build.)
#[test]
fn a_few_changed_brushes_put_in_place_are_a_filing_of_all() {
    for (map, seed) in [("Lift_1970s_Test.json", 5), ("Elevator_Test.json", 6)] {
        let mut w = load(map);
        let mut rng = Lcg(seed);
        let mut g = SpatialGrid::new();
        g.adopt_prep(BrushPrep::new());
        g.populate(&mut w, &Still, &GeoCache::new());
        for round in 0..120 {
            for _ in 0..1 + rng.below(4) {
                let h = some_brush(&w, &mut rng).unwrap();
                let rec = w.brushes.record(h).unwrap();
                let at = rec.get("pos").and_then(Value::as_vec3).unwrap_or([0.0; 3]);
                let on = |k: &str| !rec.get(k).is_some_and(Value::truthy);
                let (key, to) = match rng.below(7) {
                    0..=2 => ("hidden", Value::Bool(on("hidden"))),
                    3 | 4 => ("pos", vec3(at.map(|v| v + 700.0 * rng.unit()))),
                    5 => ("is_trigger", Value::Bool(on("is_trigger"))),
                    _ => ("size", vec3([40.0, 60.0, 900.0 + 800.0 * rng.unit()])),
                };
                w.set_brush_field(h, key, to);
                if rng.below(4) == 0 {
                    let r = rng.below(w.brushes.len());
                    let parked = w.brushes.is_parked(r);
                    w.park_brushes([r], !parked);
                }
            }
            g.sync(&mut w, &Still, &GeoCache::new());
            let mut all = SpatialGrid::new();
            all.populate(&mut w, &Still, &GeoCache::new());
            assert_same(&g, &all, &format!("{map}, round {round}"));
            all.detach(&mut w);
        }
    }
}
