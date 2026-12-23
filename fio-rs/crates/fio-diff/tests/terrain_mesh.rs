//! The drawn terrain against Python's: height grids at each detail, Blocks
//! meshes, grass blades, what a frame publishes (range, walls, weld), and
//! which chunks are built at which detail along camera paths.
//!
//! `diff/fixtures/terrain/mesh.json` is written by
//! `diff/python/emit_terrain_mesh_fixtures.py`. The tests after it hold the
//! Rust side to itself: any number of threads builds the same data, an edit
//! rebuilds the chunks it touches and no other, and the same terrain again
//! rebuilds nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fio_diff::{load_world, load_world_doc, workspace_root};
use fio_format::gltf::base64_decode;
use fio_json::{Map, Value};
use fio_sim::terrain::mesh::Grid;
use fio_sim::terrain::paint::Paint;
use fio_sim::terrain::sculpt::{self, Stroke, Tool};
use fio_sim::terrain::table::{build, build_all, Ground, Job, Product, Source, What};
use fio_sim::terrain::{grass, kept, records, TerraceMode, TerrainSet};

fn fixture() -> Value {
    let path = workspace_root().join("diff/fixtures/terrain/mesh.json");
    fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).unwrap()
}

fn floats(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect()
}

fn int(v: &Value) -> i64 {
    v.as_f64().unwrap() as i64
}

fn f32s(v: &Value) -> Vec<f32> {
    base64_decode(v.as_str().unwrap())
        .unwrap()
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect()
}

fn records_doc(records: &[Value]) -> Value {
    let mut doc = Map::new();
    doc.insert("brushes", Value::Array(vec![]));
    doc.insert("things", Value::Array(vec![]));
    doc.insert("terrain_data", records[0].clone());
    if records.len() > 1 {
        doc.insert("additional_terrains", Value::Array(records[1..].to_vec()));
    }
    Value::Object(doc)
}

fn set_of(case: &Value) -> TerrainSet {
    let world = match case.get("map").and_then(Value::as_str) {
        Some(map) => load_world(&workspace_root().join("..").join(map)).unwrap(),
        None => load_world_doc(&records_doc(arr(case, "records"))).unwrap(),
    };
    let mut set = TerrainSet::from_level(&world).expect("the map's terrain");
    if let Some(e) = case.get("extent").and_then(Value::as_array) {
        let e: Vec<f64> = e.iter().map(|v| v.as_f64().unwrap()).collect();
        set.fill_world([e[0], e[1], e[2], e[3]]);
    }
    set
}

fn paints(case: &Value) -> Vec<Paint> {
    let doc = match case.get("map").and_then(Value::as_str) {
        Some(map) => load_world(&workspace_root().join("..").join(map)).unwrap(),
        None => load_world_doc(&records_doc(arr(case, "records"))).unwrap(),
    };
    kept(&records(&doc))
        .iter()
        .map(|r| Paint::from_dict(r, None))
        .collect()
}

/// The furthest two runs of floats are apart, `f32::INFINITY` when they
/// differ in length.
fn apart(got: &[f32], want: &[f32]) -> f32 {
    if got.len() != want.len() {
        return f32::INFINITY;
    }
    got.iter()
        .zip(want)
        .map(|(g, w)| {
            if g.is_nan() {
                f32::INFINITY
            } else {
                (g - w).abs()
            }
        })
        .fold(0.0, f32::max)
}

fn averages(fx: &Value) -> [[f64; 3]; 4] {
    let rows: Vec<[f64; 3]> = arr(fx, "averages")
        .iter()
        .map(|r| floats(r).try_into().unwrap())
        .collect();
    rows.try_into().unwrap()
}

#[test]
fn drawn_terrain_matches_python() {
    let fx = fixture();
    let averages = averages(&fx);
    let mut bad: Vec<String> = Vec::new();
    let (mut grids, mut blocks, mut blades) = (0, 0, 0);
    for case in arr(&fx, "cases") {
        let name = case.get("name").and_then(Value::as_str).unwrap();
        let set = set_of(case);
        let paints = paints(case);
        let frames = set.frames();
        let rows = arr(case, "terrains");
        assert_eq!(rows.len(), set.terrains.len(), "{name}");
        for (i, (row, t)) in rows.iter().zip(&set.terrains).enumerate() {
            let at = format!("{name} [{i}]");
            let frame = &frames[i];
            let mut near = |what: &str, got: &[f64], want: &[f64], tol: f64| {
                let ok = got.len() == want.len()
                    && got.iter().zip(want).all(|(g, w)| (g - w).abs() <= tol);
                if !ok {
                    bad.push(format!("{at}: {what}: rust {got:?}, python {want:?}"));
                }
            };
            near(
                "range",
                &frame.range,
                &floats(row.get("range").unwrap()),
                1e-3,
            );

            // The walls. A Blocks terrain's strata are Rust's alone.
            let want = row.get("skirt").and_then(Value::as_array);
            let mut own = frame.clone();
            if t.look.appearance.strata_blocks {
                own.skirt = None;
            }
            let frame = &own;
            assert_eq!(frame.skirt.is_some(), want.is_some(), "{at}: skirt");
            // Subtract's cuts do not move Rust's walls, nor a neighbour's.
            let cut = t.has_cuts() || frame.welded && set.terrains.iter().any(|t| t.has_cuts());
            if let Some(s) = frame.skirt.as_ref().filter(|_| !cut) {
                let got = [&s.edge[..], &[s.floor, s.low, s.high]].concat();
                near("skirt", &got, &floats(row.get("skirt").unwrap()), 1e-3);
                let got = [s.basement, s.meta, s.band, s.soil];
                near("strata", &got, &floats(row.get("strata").unwrap()), 1e-3);
            }

            // The weld, its neighbours in the group's order.
            let want = row.get("weld").filter(|w| w.get("band").is_some());
            assert_eq!(frame.weld.is_some(), want.is_some(), "{at}: weld");
            if let (Some(got), Some(want)) = (&frame.weld, want) {
                let waves = |v: &Value| -> Vec<f64> {
                    v.as_array().unwrap().iter().flat_map(floats).collect()
                };
                let hole = |v: &Value| v.as_array().map(|_| floats(v)).unwrap_or_default();
                let got_hole = |h: Option<[f64; 4]>| h.map(Vec::from).unwrap_or_default();
                near(
                    "weld band",
                    &[got.band, got.reach],
                    &[
                        want.get("band").and_then(Value::as_f64).unwrap(),
                        want.get("reach").and_then(Value::as_f64).unwrap(),
                    ],
                    0.0,
                );
                near(
                    "weld waves",
                    &got.waves.concat(),
                    &waves(want.get("waves").unwrap()),
                    1e-12,
                );
                assert_eq!(got.looks.len(), arr(want, "rects").len(), "{at}: looks");
                for (k, look) in got.looks.iter().enumerate() {
                    near(
                        "weld rect",
                        &look.rect,
                        &floats(&arr(want, "rects")[k]),
                        0.0,
                    );
                    near(
                        "weld hole",
                        &got_hole(look.hole),
                        &hole(&arr(want, "holes")[k]),
                        0.0,
                    );
                    near(
                        "own hole",
                        &got_hole(look.own_hole),
                        &hole(&arr(want, "own_holes")[k]),
                        0.0,
                    );
                    let want = waves(&arr(want, "look_waves")[k]);
                    near("look waves", &look.waves.concat(), &want, 1e-12);
                }
            }
            let active = row.get("grass_active").is_some_and(Value::truthy);
            assert_eq!(frame.grass, active, "{at}: grass");

            // The biome's colours, as the shader reads them.
            let g = arr(row, "gradient");
            let rows = t.look.gradient_rows();
            assert_eq!(rows.count as i64, int(&g[0]), "{at}: gradient");
            let split = |rows: &[[f32; 4]]| -> (Vec<f32>, Vec<f32>) {
                (
                    rows.iter().flat_map(|r| [r[0], r[1], r[2]]).collect(),
                    rows.iter().map(|r| r[3]).collect(),
                )
            };
            let ((c, h), (d, w)) = (split(&rows.color), split(&rows.delta));
            for (k, got) in [h, c, w, d].iter().enumerate() {
                assert_eq!(*got, f32s(&g[k + 1]), "{at}: gradient {k}");
            }

            // Walls, pinned chunks and holes, by chunk.
            let coords = |key: &str| -> BTreeSet<Vec<i64>> {
                arr(row, key)
                    .iter()
                    .map(|c| c.as_array().unwrap().iter().map(int).collect())
                    .collect()
            };
            let (mut sides, mut pinned, mut in_hole) =
                (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
            for x in t.min_chunk_x..=t.max_chunk_x {
                for z in t.min_chunk_z..=t.max_chunk_z {
                    if frame.skirt.is_some() {
                        for (s, _) in t.edge_sides((x, z)).iter().enumerate().filter(|s| *s.1) {
                            sides.insert(vec![x, z, s as i64]);
                        }
                    }
                    if t.joined_edge((x, z)) {
                        pinned.insert(vec![x, z]);
                    }
                    if t.hole_chunk((x, z)) {
                        in_hole.insert(vec![x, z]);
                    }
                }
            }
            assert_eq!(sides, coords("sides"), "{at}: walls");
            assert_eq!(pinned, coords("pinned"), "{at}: pinned");
            assert_eq!(in_hole, coords("in_hole"), "{at}: holes");

            for g in arr(row, "grids") {
                let g = g.as_array().unwrap();
                let (c, res) = ((int(&g[0]), int(&g[1])), int(&g[2]) as u32);
                let (got, want) = (t.grid(c, res), f32s(&g[3]));
                let off = apart(&got.heights, &want);
                if off > 1e-3 {
                    bad.push(format!("{at}: grid {c:?} at {res}: {off} apart"));
                }
                grids += 1;
            }
            for b in arr(row, "blocks") {
                let b = b.as_array().unwrap();
                let c = (int(&b[0]), int(&b[1]));
                let mesh = t.block_mesh(c, frame.range, None).0;
                let got: Vec<f32> = mesh
                    .iter()
                    .step_by(int(&b[3]) as usize)
                    .flatten()
                    .copied()
                    .collect();
                let off = apart(&got, &f32s(&b[4]));
                if mesh.len() as i64 != int(&b[2]) || off > 1e-3 {
                    bad.push(format!(
                        "{at}: blocks {c:?}: {} vertices for {}, {off} apart",
                        mesh.len(),
                        int(&b[2])
                    ));
                }
                blocks += 1;
            }
            for b in arr(row, "grass") {
                let b = b.as_array().unwrap();
                let c = (int(&b[0]), int(&b[1]));
                let grid = t.grid(c, 48);
                let ground = grass::Ground {
                    frame,
                    paint: &paints[i],
                    averages: Some(&averages),
                };
                let range = [grid.low as f64, grid.high as f64];
                let field = t.grass_blades(c, range, &ground);
                let got: Vec<f32> = field
                    .iter()
                    .step_by(int(&b[3]) as usize)
                    .flatten()
                    .copied()
                    .collect();
                let off = apart(&got, &f32s(&b[4]));
                if field.len() as i64 != int(&b[2]) || off > 2e-3 {
                    bad.push(format!(
                        "{at}: grass {c:?}: {} blades for {}, {off} apart",
                        field.len(),
                        int(&b[2])
                    ));
                }
                blades += field.len();
            }
        }
    }
    assert!(bad.is_empty(), "{} differ:\n{}", bad.len(), bad.join("\n"));
    assert!(
        grids > 80 && blocks > 10 && blades > 5000,
        "{grids} {blocks} {blades}"
    );
}

/// The product a job stands for, without the work.
fn empty(job: &Job) -> Product {
    match job.what {
        What::Ground { res } => Product::Grid(Grid {
            res,
            heights: Vec::new(),
            low: 0.0,
            high: 0.0,
        }),
        What::Grass => Product::Grass(Vec::new()),
    }
}

#[test]
fn detail_is_asked_for_as_python_asks() {
    let fx = fixture();
    let mut asked = 0;
    for case in arr(&fx, "lod") {
        let name = case.get("name").and_then(Value::as_str).unwrap();
        let mut ground = Ground::default();
        ground.adopt(Some(source(set_of(case), &[])));
        let stream = case.get("stream").and_then(Value::as_f64);
        for (n, f) in arr(case, "frames").iter().enumerate() {
            let f = f.as_array().unwrap();
            let cam = [f[0].as_f64().unwrap(), f[1].as_f64().unwrap()];
            let jobs = ground.advance(cam, stream, None);
            // Python takes its terrains in turn, Rust the nearest first.
            let got: BTreeSet<Vec<i64>> = jobs
                .iter()
                .map(|j| {
                    let What::Ground { res } = j.what else {
                        panic!("grass")
                    };
                    vec![j.terrain as i64, j.coord.0, j.coord.1, res as i64]
                })
                .collect();
            let want: BTreeSet<Vec<i64>> = f[3]
                .as_array()
                .unwrap()
                .iter()
                .map(|j| j.as_array().unwrap().iter().map(int).collect())
                .collect();
            assert_eq!(got, want, "{name}: frame {n}");
            asked += got.len();
            for j in &jobs {
                ground.store(j, empty(j));
            }
            let held: Vec<f64> = ground
                .tables
                .iter()
                .map(|t| t.chunks.len() as f64)
                .collect();
            assert_eq!(held, floats(&f[2]), "{name}: chunks after frame {n}");
        }
    }
    assert!(asked > 2000, "{asked}");
}

/// A source of `set` with nothing painted but `paint`.
fn source(set: TerrainSet, paint: &[Paint]) -> Source {
    let n = set.terrains.len();
    let paint = (0..n)
        .map(|i| paint.get(i).cloned().unwrap_or_default())
        .collect();
    Source::new(Arc::new(set), paint, Some(Arc::new([[0.5; 3]; 4])))
}

/// Build all that is due until nothing is; how many jobs that took, by
/// terrain and chunk (grass apart).
fn settle(ground: &mut Ground) -> BTreeMap<(usize, (i64, i64), bool), usize> {
    let mut out = BTreeMap::new();
    for _ in 0..40 {
        let jobs = ground.advance([0.0, 0.0], None, None);
        if jobs.is_empty() && !ground.settling() {
            break;
        }
        let src = ground.source().unwrap().clone();
        for (j, made) in jobs.iter().zip(build_all(&src, &jobs)) {
            let grass = matches!(j.what, What::Grass);
            *out.entry((j.terrain, j.coord, grass)).or_insert(0) += 1;
            ground.store(j, made);
        }
    }
    out
}

/// Every float a ground holds, by chunk.
fn contents(ground: &Ground) -> BTreeMap<(usize, (i64, i64)), Vec<u32>> {
    let mut out = BTreeMap::new();
    for (i, t) in ground.tables.iter().enumerate() {
        for (c, chunk) in &t.chunks {
            let mut bits = vec![chunk.res];
            if let Some(g) = &chunk.grid {
                bits.extend(g.data.heights.iter().map(|h| h.to_bits()));
            }
            if let Some(b) = &chunk.blocks {
                bits.extend(b.data.iter().flatten().map(|h| h.to_bits()));
            }
            if let Some(b) = &chunk.grass {
                bits.extend(b.data.iter().flatten().map(|h| h.to_bits()));
            }
            out.insert((i, *c), bits);
        }
    }
    out
}

fn small(id: &str, more: &str) -> Value {
    let text = format!(
        r#"{{"id":"{id}","seed":5,"chunk_size":256.0,"min_chunk_x":-3,"max_chunk_x":2,
        "min_chunk_z":-3,"max_chunk_z":2,"biome":"grassy_hills","grass_enabled":true,
        "grass_density":0.02,"sculpt_grid_resolution":4.0{more}}}"#
    );
    fio_json::parse_bytes(text.as_bytes()).unwrap()
}

fn set(records: &[Value]) -> TerrainSet {
    TerrainSet::from_level(&load_world_doc(&records_doc(records)).unwrap()).unwrap()
}

/// Three looks of terrain: plain and welded, terraced, Blocks.
fn sets() -> Vec<(&'static str, Box<dyn Fn(&str) -> TerrainSet + Sync>)> {
    let beside = r#","offset_x":1536.0"#;
    vec![
        ("plain", Box::new(|m: &str| set(&[small("a", m)]))),
        (
            "welded",
            Box::new(move |m: &str| set(&[small("a", m), small("b", beside)])),
        ),
        (
            "blocks",
            Box::new(|m: &str| {
                let look = r#","appearance":{"terrace_mode":"blocks","block_size":16.0}"#;
                set(&[small("a", &format!("{look}{m}"))])
            }),
        ),
    ]
}

#[test]
fn any_number_of_threads_builds_the_same_ground() {
    for (name, make) in sets() {
        let run = |threads: usize| {
            fio_par::with_threads(threads, || {
                let mut g = Ground::default();
                g.adopt(Some(source(make(""), &[])));
                settle(&mut g);
                contents(&g)
            })
        };
        let one = run(1);
        assert!(one.len() >= 36, "{name}");
        assert!(one == run(4), "{name}");
    }
}

#[test]
fn an_edit_rebuilds_the_chunks_it_touches_and_no_other() {
    let sculpt = |cells: &str| format!(r#","sculpt_offsets":[{cells}]"#);
    // One cell in the middle of a chunk, one on a corner, one by the join.
    let edits = [
        ("middle", "[42,42,60.0]", 1..=4),
        ("corner", "[2,2,60.0],[0,0,30.0],[-2,-2,-30.0]", 4..=4),
        ("by the join", "[190,-22,80.0]", 1..=8),
    ];
    for (name, make) in sets() {
        for (what, cells, count) in &edits {
            let at = format!("{name}, {what}");
            let mut g = Ground::default();
            g.adopt(Some(source(make(""), &[])));
            settle(&mut g);
            let before = contents(&g);
            g.adopt(Some(source(make(&sculpt(cells)), &[])));
            let built = settle(&mut g);
            let after = contents(&g);
            // The same as building it all afresh.
            let mut fresh = Ground::default();
            fresh.adopt(Some(source(make(&sculpt(cells)), &[])));
            settle(&mut fresh);
            assert!(after == contents(&fresh), "{at}: not as built afresh");
            let grounds: BTreeSet<_> = built.keys().filter(|k| !k.2).map(|k| (k.0, k.1)).collect();
            assert!(count.contains(&grounds.len()), "{at}: {grounds:?}");
            assert!(built.values().all(|&n| n == 1), "{at}: {built:?}");
            let moved = before.keys().filter(|k| before[k] != after[k]).count();
            assert!(moved > 0, "{at}: nothing moved");
            // Undone, the first ground again.
            g.adopt(Some(source(make(""), &[])));
            settle(&mut g);
            assert!(contents(&g) == before, "{at}: undo");
        }
    }
}

#[test]
fn the_same_terrain_again_rebuilds_nothing() {
    for (name, make) in sets() {
        let mut g = Ground::default();
        g.adopt(Some(source(make(""), &[])));
        assert!(!settle(&mut g).is_empty());
        // Play's own copy of the map, and the editor's again after it.
        for _ in 0..2 {
            g.adopt(Some(source(make(""), &[])));
            assert!(settle(&mut g).is_empty(), "{name}");
        }
        // A look only the shader reads.
        g.adopt(Some(source(make(r#","solid":false"#), &[])));
        assert!(settle(&mut g).is_empty(), "{name}: solid");
    }
}

#[test]
fn a_build_overtaken_by_an_edit_is_dropped() {
    let make = |m: &str| set(&[small("a", m)]);
    let mut g = Ground::default();
    g.adopt(Some(source(make(""), &[])));
    let jobs = g.advance([0.0, 0.0], None, None);
    let old = g.source().unwrap().clone();
    g.adopt(Some(source(make(r#","height_gain":2.0"#), &[])));
    let again = g.advance([0.0, 0.0], None, None);
    assert_eq!(again.len(), jobs.len());
    for j in &jobs {
        g.store(j, build(&old, j));
    }
    assert!(g.tables[0].chunks.values().all(|c| !c.is_built()));
    let new = g.source().unwrap().clone();
    for j in &again {
        g.store(j, build(&new, j));
    }
    settle(&mut g);
    let mut fresh = Ground::default();
    fresh.adopt(Some(source(make(r#","height_gain":2.0"#), &[])));
    settle(&mut fresh);
    assert!(contents(&g) == contents(&fresh));
}

/// Mesh times of the shipped terrains: `cargo test --release ... -- --ignored
/// --nocapture`.
#[test]
#[ignore = "timing"]
fn build_times() {
    let maps = std::fs::read_dir(workspace_root().join("../maps")).unwrap();
    let mut maps: Vec<_> = maps.map(|m| m.unwrap().path()).collect();
    maps.sort();
    for map in maps
        .iter()
        .filter(|m| m.extension().is_some_and(|e| e == "json"))
    {
        let Ok(world) = load_world(map) else { continue };
        let Some(set) = TerrainSet::from_level(&world) else {
            continue;
        };
        let paint: Vec<Paint> = kept(&records(&world))
            .iter()
            .map(|r| Paint::from_dict(r, None))
            .collect();
        let (chunks, blocks) = (
            set.terrains[0].max_chunk_x - set.terrains[0].min_chunk_x + 1,
            set.terrains[0].shape.mode == TerraceMode::Blocks,
        );
        for threads in [1, 4] {
            let mut best = [f64::INFINITY; 2];
            for _ in 0..5 {
                fio_par::with_threads(threads, || {
                    let t0 = std::time::Instant::now();
                    let src = source(set.clone(), &paint);
                    let t1 = std::time::Instant::now();
                    let mut g = Ground::default();
                    g.adopt(Some(src));
                    settle(&mut g);
                    best[0] = best[0].min((t1 - t0).as_secs_f64() * 1e3);
                    best[1] = best[1].min(t1.elapsed().as_secs_f64() * 1e3);
                });
            }
            println!(
                "{:28} {chunks}x{chunks} blocks {blocks} {threads} threads: frames {:.2} ms, chunks {:.2} ms",
                map.file_stem().unwrap().to_string_lossy(),
                best[0],
                best[1]
            );
        }
    }
}

/// Draw a brush over `set`'s first terrain through `way`, the view following
/// each move as the editor's does; the ground, its set, and the jobs.
fn stroke(
    set: TerrainSet,
    tool: Tool,
    way: &[[f64; 2]],
) -> (Ground, TerrainSet, BTreeSet<(usize, (i64, i64))>) {
    let mut ground = Ground::default();
    ground.adopt(Some(source(set.clone(), &[])));
    settle(&mut ground);
    let mut cells = set.terrains[0].sculpt_cells().clone();
    let mut stroke = Stroke::new(tool, 4.0, 60.0, 30.0);
    let mut built = BTreeSet::new();
    for &at in way {
        let rects = stroke.to(Arc::make_mut(&mut cells), at);
        let now = ground.source().unwrap().set.sculpted(0, cells.clone());
        ground.retouch(Arc::new(now), None, &rects);
        built.extend(settle(&mut ground).into_keys().map(|k| (k.0, k.1)));
    }
    (ground, set.sculpted(0, cells), built)
}

#[test]
fn a_stroke_leaves_the_ground_a_fresh_build_makes() {
    for (name, make) in sets() {
        // Over a chunk's corner, and for the welded pair over their border.
        let way: Vec<[f64; 2]> = match name {
            "welded" => (0..12).map(|i| [700.0 + 10.0 * i as f64, 250.0]).collect(),
            _ => (0..12).map(|i| [200.0 + 10.0 * i as f64, 250.0]).collect(),
        };
        let run = |threads| fio_par::with_threads(threads, || stroke(make(""), Tool::Raise, &way));
        let (live, sculpted, built) = run(4);
        let total: usize = live.tables.iter().map(|t| t.chunks.len()).sum();
        assert!(
            !built.is_empty() && built.len() <= 8,
            "{name}: {built:?} of {total}"
        );
        // As a new view of the same terrains with the ranges the stroke
        // began with: every float, so no chunk is left behind its
        // neighbour (a seam).
        let mut fresh = Ground::default();
        fresh.adopt(Some(source(make(""), &[])));
        let all = [[-1e6, 1e6, -1e6, 1e6]];
        fresh.retouch(Arc::new(sculpted), None, &all);
        settle(&mut fresh);
        assert!(contents(&live) == contents(&fresh), "{name}");
        assert!(contents(&live) == contents(&run(1).0), "{name}: one core");
    }
}

#[test]
fn neighbours_share_their_edges_after_a_stroke() {
    let way = [[256.0, 256.0], [300.0, 200.0], [256.0, 90.0]];
    let (g, _, _) = stroke(set(&[small("a", "")]), Tool::Raise, &way);
    let chunks = &g.tables[0].chunks;
    let mut met = 0;
    for (&(x, z), c) in chunks {
        let (Some(a), Some(b)) = (
            &c.grid,
            chunks.get(&(x + 1, z)).and_then(|c| c.grid.as_ref()),
        ) else {
            continue;
        };
        let (a, b) = (&a.data, &b.data);
        if a.res != b.res {
            continue;
        }
        // Rows of `res + 3` samples, the outer ones past the edge.
        let w = a.res as usize + 3;
        assert_eq!(a.heights.len(), w * w);
        for i in 1..w - 1 {
            let rows = a.heights[(w - 2) * w + i] == b.heights[w + i];
            let columns = a.heights[i * w + w - 2] == b.heights[i * w + 1];
            assert!(rows || columns, "{x} {z} {i}");
            met += 1;
        }
    }
    assert!(met > 200, "{met}");
}

#[test]
fn a_drag_is_the_same_however_often_it_is_looked_at() {
    let run = |n: usize| {
        let mut cells = sculpt::Cells::new();
        let mut s = Stroke::new(Tool::Raise, 4.0, 40.0, 25.0);
        for i in 0..=n {
            s.to(&mut cells, [300.0 * i as f64 / n as f64, 12.0]);
        }
        cells
    };
    // The ridge is as high as a click's peak, along the whole way.
    let (few, many) = (run(3), run(60));
    for x in 0..70 {
        let (a, b) = (few[&(x, 3)], many[&(x, 3)]);
        assert!(a <= 25.0 && a > 21.0 && (a - b).abs() < 3.0, "{x}: {a} {b}");
    }
    let mut click = sculpt::Cells::new();
    let mut s = Stroke::new(Tool::Raise, 4.0, 40.0, 25.0);
    s.to(&mut click, [10.0, 12.0]);
    let mut dab = sculpt::Cells::new();
    sculpt::dab(&mut dab, 4.0, Tool::Raise, [10.0, 12.0], 40.0, 25.0);
    assert!(click == dab);
}

/// What a frame of a stroke costs on a shipped terrain: `cargo test --release
/// ... -- --ignored --nocapture`.
#[test]
#[ignore = "timing"]
fn stroke_times() {
    let map = workspace_root().join("../maps/Terrain_Test_small2.json");
    let set = TerrainSet::from_level(&load_world(&map).unwrap()).unwrap();
    let mut ground = Ground::default();
    ground.adopt(Some(source(set.clone(), &[])));
    settle(&mut ground);
    let res = set.terrains[0].sculpt_grid_resolution;
    let mut cells = set.terrains[0].sculpt_cells().clone();
    let mut stroke = Stroke::new(Tool::Raise, res, 50.0, 20.0);
    let mut times = Vec::new();
    for i in 0..60 {
        let from = std::time::Instant::now();
        let rects = stroke.to(Arc::make_mut(&mut cells), [8.0 * i as f64 - 240.0, 100.0]);
        let now = ground.source().unwrap().set.sculpted(0, cells.clone());
        ground.retouch(Arc::new(now), None, &rects);
        let built = settle(&mut ground).len();
        times.push((from.elapsed().as_secs_f64() * 1e3, built));
    }
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!("median {:?}, worst {:?} (ms, builds)", times[30], times[59]);
}
