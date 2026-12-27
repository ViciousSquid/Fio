//! The drawn terrain: the same data on any number of cores and every system,
//! an edit rebuilds the chunks it touches and no other, and the same terrain
//! again rebuilds nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fio_diff::{check_digests, load_world, load_world_doc, workspace_root};
use fio_json::{Map, Value};
use fio_sim::sha256::Sha256;
use fio_sim::terrain::paint::Paint;
use fio_sim::terrain::sculpt::{self, Stroke, Tool};
use fio_sim::terrain::table::{build, build_all, Ground, Source, What};
use fio_sim::terrain::{kept, records, TerraceMode, TerrainSet};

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

/// Heights, blocks and blades of grass, to the last bit
/// (`tests/diff/portable_digests.json`; `FIO_DIFF_BLESS=1` after a change that
/// is meant).
#[test]
fn the_ground_is_what_it_was() {
    let digest = |(name, make): (&str, Box<dyn Fn(&str) -> TerrainSet + Sync>)| {
        let mut g = Ground::default();
        g.adopt(Some(source(make(""), &[])));
        settle(&mut g);
        let mut digest = Sha256::new();
        for bits in contents(&g).values().flatten() {
            digest.update(&bits.to_le_bytes());
        }
        (format!("terrain, {name}"), digest.hexdigest())
    };
    check_digests(&sets().into_iter().map(digest).collect::<Vec<_>>());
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
    let maps = fio_format::pack_maps::files(&workspace_root().join("maps"));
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
    let map = workspace_root().join("maps/Terrain_Test_small2.json");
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
