//! The terrains the 3D view draws (`terrain.rs`): what F5 and Stop build
//! again (nothing), and that the background workers make what a scripted
//! run makes in place.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fio_app::terrain::{Eye, TerrainView};
use fio_editor::Editor;
use fio_entities::EntityContext;
use fio_sim::session::PlaySession;

fn root() -> PathBuf {
    PathBuf::from(format!("{}/../..", env!("CARGO_MANIFEST_DIR")))
}

fn open(map: &str) -> Editor {
    let root = root();
    let registry = fio_editor::default_registry(Some(&root));
    // (A map of the tests' own, or a shipped one.)
    let own = root.join(format!("tests/diff/maps/{map}.json"));
    let map = if own.is_file() {
        own
    } else {
        root.join(format!("maps/{map}.json"))
    };
    Editor::open(
        map.to_str().unwrap(),
        registry,
        EntityContext::deterministic(),
    )
    .unwrap()
}

const EYE: Eye = Eye {
    pos: [0.0, 300.0, 0.0],
    forward: [1.0, 0.0, 0.0],
};
const BOUNDS: ([f64; 3], [f64; 3]) = ([-2000.0; 3], [2000.0; 3]);

fn sync(v: &mut TerrainView, ed: &Editor, play: Option<&PlaySession>) {
    v.sync(&ed.world, play, &EYE, 1, BOUNDS, None);
}

/// A view that builds where asked.
fn scripted() -> TerrainView {
    let mut v = TerrainView::default();
    v.wait = true;
    v
}

/// The id of everything built: what the renderer uploads by.
fn ids(v: &TerrainView) -> BTreeMap<(usize, (i64, i64)), [u64; 3]> {
    let mut out = BTreeMap::new();
    for (i, t) in v.ground.tables.iter().enumerate() {
        for (&c, chunk) in &t.chunks {
            let of = [
                chunk.grid.as_ref().map_or(0, |b| b.id),
                chunk.blocks.as_ref().map_or(0, |b| b.id),
                chunk.grass.as_ref().map_or(0, |b| b.id),
            ];
            out.insert((i, c), of);
        }
    }
    out
}

#[test]
fn f5_and_stop_build_no_terrain_again() {
    for map in [
        "Terrain_Test_small2",
        "Terrain_Test_medium",
        "BigWorld_streaming_test",
    ] {
        let mut ed = open(map);
        let mut v = scripted();
        sync(&mut v, &ed, None);
        let (first, built) = (ids(&v), v.builds);
        assert!(
            first.len() >= 25 && built >= 25,
            "{map}: {} chunks, {built} builds",
            first.len()
        );
        let editors = v.ground.source().unwrap().set.clone();
        for press in 0..2 {
            let s = PlaySession::start_prepared(&mut ed.world, &root(), &mut ed.grid_prep)
                .unwrap_or_else(|| panic!("{map}: no start"));
            // The very terrains the editor parsed (Big World's fill apart).
            let plays = s.terrain.as_ref().unwrap();
            assert!(
                Arc::ptr_eq(plays, &editors) || map.starts_with("BigWorld"),
                "{map}"
            );
            for _ in 0..3 {
                sync(&mut v, &ed, Some(&s));
            }
            assert_eq!(
                (v.builds, ids(&v)),
                (built, first.clone()),
                "{map}: F5 {press}"
            );
            if let Some(prep) = s.stop(&mut ed.world) {
                ed.grid_prep = prep;
            }
            for _ in 0..3 {
                sync(&mut v, &ed, None);
            }
            assert_eq!(
                (v.builds, ids(&v)),
                (built, first.clone()),
                "{map}: Stop {press}"
            );
        }
    }
}

#[test]
fn the_background_builds_what_a_scripted_run_does() {
    let ed = open("Terrain_Test_small2");
    let mut here = scripted();
    sync(&mut here, &ed, None);
    let mut there = TerrainView::default();
    // The grass waits for the ground's textures, which nothing loads here.
    let start = Instant::now();
    sync(&mut there, &ed, None);
    while there.loading() || there.ground.tables.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(120), "still building");
        std::thread::sleep(Duration::from_millis(2));
        sync(&mut there, &ed, None);
    }
    assert_eq!(here.builds, there.builds);
    let (a, b) = (
        &here.ground.tables[0].chunks,
        &there.ground.tables[0].chunks,
    );
    assert_eq!(a.len(), b.len());
    for (c, chunk) in a {
        let same = chunk.grid.as_ref().map(|g| &g.data) == b[c].grid.as_ref().map(|g| &g.data);
        assert!(same, "{c:?}");
    }
}

#[test]
fn debug_tables_list_the_chunks() {
    let ed = open("Terrain_Test_small2");
    let mut v = scripted();
    assert!(fio_sim::debug_tables::terrain_table(&v.ground).is_none());
    sync(&mut v, &ed, None);
    let t = fio_sim::debug_tables::terrain_table(&v.ground).unwrap();
    assert_eq!(t.count, 25);
    let set = |name: &str| {
        t.field(name)
            .unwrap()
            .data
            .iter()
            .filter(|b| **b != 0)
            .count()
    };
    assert_eq!((set("built"), set("dirty"), set("live")), (25, 0, 25));
    assert!(t
        .fields
        .iter()
        .all(|(n, a)| a.rows() == 25 || panic!("{n}")));
}

#[test]
fn a_map_without_terrain_makes_none() {
    let ed = open("Light_Test");
    let mut v = TerrainView::default();
    sync(&mut v, &ed, None);
    assert!(!v.enabled() && !v.loading() && v.builds == 0 && v.layers.is_none());
}
