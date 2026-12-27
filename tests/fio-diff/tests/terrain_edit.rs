//! The Terrain Editor's edits: what each control does to a terrain's record,
//! the sculpt after dabs, the paint of stamps, and sides that are pulled.

use std::collections::BTreeSet;
use std::sync::Arc;

use fio_diff::check_digests;
use fio_json::{Map, Value};
use fio_sim::sha256::Sha256;
use fio_sim::terrain::edit::{self, GrassEdit};
use fio_sim::terrain::paint::Paint;
use fio_sim::terrain::sculpt::{self, Cells, Tool};
use fio_sim::terrain::stamps::{Image, Images, PaintEdit, Stamp};
use fio_sim::terrain::Terrain;

/// `Terrain.sculpt_grid_resolution` of a new terrain.
const SCULPT_RESOLUTION: f64 = 4.0;

const ID: &str = "0123456789abcdef0123456789abcdef";

/// `rec` has these: `{"appearance.preset": "custom", ...}`.
fn has(what: &str, rec: &Map, wanted: &str) {
    let wanted = fio_json::parse(wanted).unwrap();
    for (path, want) in wanted.as_object().unwrap().iter() {
        let mut keys = path.split('.');
        let first = rec.get(keys.next().unwrap());
        let got = keys.fold(first, |v, k| v?.get(k));
        assert_eq!(got, Some(want), "{what}: {path}");
    }
}

fn options(text: &str) -> Map {
    fio_json::parse(text).unwrap().as_object().unwrap().clone()
}

/// Each control sets what it says and what goes with it, within its limits.
#[test]
fn every_control_leaves_a_whole_record() {
    let mut rec = edit::new_terrain(ID);
    edit::set_biome(&mut rec, "desert_mesas");
    let look = |rec: &mut Map, set: &str, wanted: &str| {
        let set_to = options(set);
        let list = set_to.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        edit::set_appearance(rec, list);
        has(set, rec, wanted);
    };
    look(
        &mut rec,
        r#"{"layer_blend": 0.12, "layer_heights": [0.6, 0.2, 0.4]}"#,
        r#"{"appearance.preset": "natural", "appearance.layer_blend": 0.12,
            "appearance.layer_heights": [0.2, 0.4, 0.6]}"#,
    );
    look(
        &mut rec,
        r#"{"terrace_mode": "smooth", "terrace_step": 500.0, "strata_layers": 200}"#,
        r#"{"appearance.preset": "custom", "appearance.terrace_mode": "smooth",
            "appearance.terrace_step": 200.0, "appearance.strata_layers": 80}"#,
    );
    edit::apply_look(&mut rec, "retro_tiles");
    has(
        "a look",
        &rec,
        r#"{"appearance.preset": "retro_tiles", "appearance.terrace_mode": "sharp",
            "appearance.palette": "dusty_tiles", "appearance.dither_levels": 12,
            "appearance.layer_heights": [0.2, 0.4, 0.6], "appearance.strata_layers": 80}"#,
    );
    look(
        &mut rec,
        r#"{"light_steps": 5}"#,
        r#"{"appearance.preset": "custom", "appearance.light_steps": 5}"#,
    );

    // A colour changed makes the palette the terrain's own; it has two at
    // least, and new ones are of its middle.
    edit::set_palette_color(&mut rec, 2, [0.1, 1.5, -0.2]);
    has(
        "a colour",
        &rec,
        r#"{"appearance.palette": "custom", "appearance.custom_palette":
            [[0.66, 0.5, 0.28], [0.76, 0.6, 0.35], [0.1, 1.0, 0.0], [0.9, 0.77, 0.5],
             [0.95, 0.84, 0.58]]}"#,
    );
    edit::resize_palette(&mut rec, 8);
    let colours = edit::palette_colors(rec.get("appearance").unwrap().as_object().unwrap());
    assert_eq!((colours.len(), colours[7]), (8, [0.76, 0.6, 0.35]));
    edit::resize_palette(&mut rec, 1);
    has(
        "two colours",
        &rec,
        r#"{"appearance.custom_palette": [[0.66, 0.5, 0.28], [0.76, 0.6, 0.35]]}"#,
    );
    edit::apply_look(&mut rec, "voxel_blocks");
    has(
        "another look",
        &rec,
        r#"{"appearance.palette": "forest_tiles", "appearance.custom_palette": null}"#,
    );

    edit::set_biome_value(&mut rec, "hills_scale", Value::Float(0.012));
    has("a value", &rec, r#"{"custom_biome.hills_scale": 0.012}"#);
    edit::set_grass(&mut rec, GrassEdit::Density(9.0));
    edit::set_grass(&mut rec, GrassEdit::Height(1000.0));
    edit::set_grass(&mut rec, GrassEdit::Color(Some([0.2, 0.9, 3.0])));
    edit::set_grass(&mut rec, GrassEdit::Range(Some([0.8, 0.2])));
    has(
        "grass",
        &rec,
        r#"{"grass_density": 0.24, "grass_height": 256.0, "grass_color": [0.2, 0.9, 1.0],
            "grass_color_custom": true, "grass_height_range": [0.2, 0.8]}"#,
    );
    // Another biome has its own layers; grass coloured by hand stays so until
    // it is told to be as the ground.
    edit::set_biome(&mut rec, "alpine_forest");
    has(
        "a biome",
        &rec,
        r#"{"biome": "Alpine Forest", "custom_biome.hills_scale": 0.004,
            "appearance.layer_heights": null, "grass_color": [0.2, 0.9, 1.0]}"#,
    );
    edit::set_grass(&mut rec, GrassEdit::Color(None));
    has(
        "grass as the ground",
        &rec,
        r#"{"grass_color": [0.18, 0.35, 0.15], "grass_color_custom": false}"#,
    );
    edit::set_mesh_scale(&mut rec, 4.0);
    has("scale", &rec, r#"{"chunk_size": 1024.0, "mesh_scale": 4.0}"#);
}

#[test]
fn a_saved_look_reads_back_whole() {
    // An edit of one option must not lose another: every preset's record
    // survives being read.
    for look in &edit::presets().looks {
        let mut rec = Map::new();
        rec.insert("appearance", Value::Object(look.record.clone()));
        let back = Value::Object(edit::appearance(&rec));
        assert_eq!(back, Value::Object(look.record.clone()), "{}", look.key);
    }
}

/// The last bits of a sculpt and of paint are the same on every system
/// (`tests/diff/portable_digests.json`).
#[test]
fn sculpt_and_paint_are_what_they_were() {
    let mut cells = Cells::new();
    let mut rec = edit::new_terrain(ID);
    for (tool, at, radius, strength) in [
        (Tool::Raise, [10.0, -7.5], 32.0, 20.0),
        (Tool::Lower, [-30.0, -7.5], 25.6, 13.0),
        (Tool::Smooth, [12.0, 0.0], 64.0, 1.0),
        (Tool::Flatten, [0.0, 0.0], 40.0, 0.9),
        (Tool::Raise, [-500.0, 480.0], 256.0, 1.0),
    ] {
        let reached = sculpt::dab(&mut cells, SCULPT_RESOLUTION, tool, at, radius, strength);
        // Each dab saved by itself: the tiles it reached, no others.
        let touched: BTreeSet<_> = sculpt::tiles_of(reached).collect();
        sculpt::write(&mut rec, &cells, SCULPT_RESOLUTION, &touched);
    }
    // What was written reads back as the cells.
    let back = Terrain::from_dict(&rec).unwrap();
    assert!(**back.sculpt_cells() == cells);
    let mut digest = Sha256::new();
    let mut sorted: Vec<_> = cells.iter().collect();
    sorted.sort_by_key(|c| *c.0);
    for ((x, z), h) in sorted {
        digest.update(&x.to_le_bytes());
        digest.update(&z.to_le_bytes());
        digest.update(&h.to_le_bytes());
    }
    let sculpted = digest.hexdigest();

    let (mut rec, t, stamps) = stamped();
    let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
    assert_eq!(p.merge(&rec, stamps, &images()), 2);
    p.write(&mut rec);
    let mut digest = Sha256::new();
    for ((x, z), tile) in Paint::from_dict(&rec, None).tiles.iter().collect::<std::collections::BTreeMap<_, _>>() {
        digest.update(&x.to_le_bytes());
        digest.update(&z.to_le_bytes());
        digest.update(&tile.rgba);
    }
    check_digests(&[
        ("terrain sculpt".into(), sculpted),
        ("terrain paint".into(), digest.hexdigest()),
    ]);
}

/// A raised place is highest where the brush is and no wider than it; what
/// is flattened is at one height.
#[test]
fn a_dab_reaches_as_far_as_its_brush() {
    let mut cells = Cells::new();
    let mut dab = |tool, radius, strength| {
        let r = sculpt::dab(&mut cells, SCULPT_RESOLUTION, tool, [0.0, 0.0], radius, strength);
        let at = |x: i64, z: i64| cells.get(&(x, z)).copied().unwrap_or(0.0);
        let _ = r;
        [at(0, 0), at(4, 0), at(7, 0), at(9, 0)]
    };
    let up = dab(Tool::Raise, 32.0, 20.0);
    assert!((up[0] - 20.0).abs() < 1e-9 && up[0] > up[1] && up[1] > up[2] && up[2] > 0.0, "{up:?}");
    assert_eq!(up[3], 0.0);
    let down = dab(Tool::Lower, 32.0, 20.0);
    assert!(down.iter().all(|v| v.abs() < 1e-9), "{down:?}");
}

/// Two pictures: squares of two colours, and stripes one can see through.
fn images() -> Images {
    let image = |w: usize, h: usize, at: &dyn Fn(usize, usize) -> [u8; 4]| {
        let rgba = (0..w * h).flat_map(|i| at(i % w, i / w)).collect();
        Some(Arc::new(Image { w, h, rgba }))
    };
    let squares = image(64, 64, &|x, y| match (x / 8 + y / 8) % 2 {
        0 => [200, 40, (x * 4) as u8, 255],
        _ => [20, 160, (y * 4) as u8, 255],
    });
    let stripes = image(48, 20, &|x, _| [250, 240, 90, if x % 6 < 3 { 255 } else { 60 }]);
    [("a.png".to_string(), squares), ("b.png".to_string(), stripes)].into_iter().collect()
}

fn same_paint(what: &str, a: &Paint, b: &Paint) {
    let keys = |p: &Paint| p.tiles.keys().copied().collect::<BTreeSet<_>>();
    assert_eq!(keys(a), keys(b), "{what}");
    for (key, tile) in &b.tiles {
        assert!(a.tiles[key].rgba == tile.rgba, "{what}: tile {key:?}");
    }
}

/// A terrain, and two stamps for it that lie over each other.
fn stamped() -> (Map, Terrain, Vec<Stamp>) {
    let rec = edit::new_terrain(ID);
    let t = Terrain::from_dict(&rec).unwrap();
    let stamps = [
        r#"{"id": "00000000000000000000000000000000", "texture": "a.png", "x": 30.0, "z": 20.0,
            "radius": 24.0, "angle": 0.0, "feather": 0.5, "opacity": 0.6, "tiled": true}"#,
        r#"{"id": "00000000000000000000000000000001", "texture": "b.png", "x": 40.0, "z": 28.0,
            "radius": 20.0, "angle": 0.4, "feather": 0.25, "opacity": 0.8, "tiled": false}"#,
    ];
    let stamps = stamps.map(|s| Stamp::from_value(&fio_json::parse(s).unwrap(), || unreachable!()).unwrap());
    (rec, t, stamps.to_vec())
}

/// Stamps put down one by one are those put down at once, and one that is
/// moved leaves nothing where it was.
#[test]
fn a_stamp_is_moved_with_all_it_painted() {
    let images = images();
    let (mut rec, t, stamps) = stamped();
    for s in &stamps {
        let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
        assert!(p.add(&rec, s.clone(), &images));
        p.write(&mut rec);
    }
    let one_by_one = Paint::from_dict(&rec, None);
    assert!(!one_by_one.tiles.is_empty());
    let place = [stamps[0].x + 7.0, stamps[0].z - 12.5];
    let mut p = PaintEdit::open(&rec, &t, Some(&one_by_one), &mut || unreachable!());
    p.place(&rec, &[(stamps[0].id.clone(), place)], &images);
    p.write(&mut rec);
    // The tiles the view holds are the ones the record is read as.
    let back = Paint::from_dict(&rec, Some(&p.paint));
    for (key, t) in &back.tiles {
        assert!(Arc::ptr_eq(t, &p.paint.tiles[key]), "{key:?}");
    }
    let (mut fresh, t, mut there) = stamped();
    [there[0].x, there[0].z] = place;
    let mut q = PaintEdit::open(&fresh, &t, None, &mut || unreachable!());
    assert_eq!(q.merge(&fresh, there, &images), 2);
    q.write(&mut fresh);
    same_paint("moved", &back, &Paint::from_dict(&fresh, None));
}

#[test]
fn paint_from_before_the_stamps_stays_under_them() {
    let images = images();
    let (mut rec, t, stamps) = stamped();
    // A map whose paint no stamp made.
    let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
    assert!(p.add(&rec, stamps[0].clone(), &images));
    p.write(&mut rec);
    rec.remove("paint_stamps");
    rec.remove("texture_paint_base");
    let plain = Paint::from_dict(&rec, None);
    let before = rec.clone();
    let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
    assert!(p.add(&rec, stamps[1].clone(), &images));
    p.write(&mut rec);
    assert!(rec.contains_key("texture_paint_base"));
    // Merging what is there changes nothing; taking it away uncovers it.
    let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
    assert_eq!(p.merge(&rec, vec![stamps[1].clone()], &images), 0);
    assert!(!p.is_changed());
    p.remove(&rec, &[stamps[1].id.clone()], &images);
    p.write(&mut rec);
    same_paint("uncovered", &Paint::from_dict(&rec, None), &plain);
    assert!(rec == before);
}

#[test]
fn painting_is_the_same_on_any_number_of_cores() {
    let run = |n: usize| {
        fio_par::with_threads(n, || {
            let (mut rec, t, stamps) = stamped();
            let mut p = PaintEdit::open(&rec, &t, None, &mut || unreachable!());
            assert_eq!(p.merge(&rec, stamps, &images()), 2);
            p.write(&mut rec);
            let mut cells = Cells::new();
            let r = sculpt::dab(&mut cells, 4.0, Tool::Raise, [3.0, 5.0], 256.0, 20.0);
            sculpt::write(&mut rec, &cells, 4.0, &sculpt::tiles_of(r).collect());
            rec
        })
    };
    assert!(run(1) == run(4));
}

/// A terrain fitted to a box has as many whole chunks as cover it, in its
/// middle, and one moved near another's edge meets it.
#[test]
fn a_terrain_fits_a_box_and_meets_its_neighbour() {
    for (lo, hi, size) in [
        ([0.0, 0.0, 0.0], [700.0, 64.0, 300.0], [768.0, 256.0]),
        ([-900.5, -32.0, 10.0], [-380.0, 200.0, 700.0], [512.0, 768.0]),
        ([0.0, 16.0, 0.0], [8.0, 24.0, 8.0], [256.0, 256.0]),
        ([0.0, 0.0, 0.0], [384.0, 64.0, 640.0], [512.0, 512.0]),
    ] {
        let mut rec = edit::new_terrain(ID);
        assert_eq!(edit::fit_to_box(&mut rec, lo, hi), Some(size), "{lo:?} {hi:?}");
        let [x0, x1, z0, z1] = Terrain::from_dict(&rec).unwrap().rect();
        assert_eq!([x1 - x0, z1 - z0], size);
        for (middle, k) in [((x0 + x1) / 2.0, 0), ((z0 + z1) / 2.0, 2)] {
            assert!((middle - (lo[k] + hi[k]) / 2.0).abs() <= 0.5, "{lo:?} {hi:?}");
        }
    }
    let fixed = Terrain::from_dict(&edit::new_terrain(ID)).unwrap();
    for (offset, by) in [
        ([1290.0, 0.0], [-10.0, 0.0]),
        ([1250.0, 25.0], [30.0, -25.0]),
        ([1330.0, 0.0], [0.0, 0.0]),
        ([-1300.0, -31.0], [20.0, 31.0]),
    ] {
        let mut rec = edit::new_terrain(ID);
        rec.insert("offset_x", Value::Float(offset[0]));
        rec.insert("offset_z", Value::Float(offset[1]));
        let moving = Terrain::from_dict(&rec).unwrap();
        let snapped = edit::snap_offset(&moving, std::slice::from_ref(&fixed));
        assert_eq!(snapped, by, "{offset:?}");
    }
}

/// Three chunks by two, sculpted across the edge it is pulled at.
fn hilly() -> Map {
    let mut rec = edit::new_terrain(ID);
    edit::set_bounds(&mut rec, [-1, 1, -1, 0]);
    let mut cells = Cells::new();
    let edge = Terrain::from_dict(&rec).unwrap().rect()[1];
    let r = sculpt::dab(&mut cells, 4.0, Tool::Raise, [edge - 40.0, 0.0], 96.0, 20.0);
    sculpt::write(&mut rec, &cells, 4.0, &sculpt::tiles_of(r).collect());
    rec
}

/// Whole chunks on a side, the sculpt cut off with what goes; heights scaled
/// about a floor, and raised.
#[test]
fn a_terrain_is_resized_by_its_sides() {
    let mut rec = hilly();
    let bounds = |rec: &Map| {
        let of = |k: &str| rec.get(k).and_then(Value::as_i64).unwrap();
        [of("min_chunk_x"), of("max_chunk_x"), of("min_chunk_z"), of("max_chunk_z")]
    };
    let rect = |rec: &Map| Terrain::from_dict(rec).unwrap().rect();
    let before = rect(&rec);
    assert!(edit::resize_chunks(&mut rec, [0, 2, 0, 1]));
    let chunk = 256.0;
    let [x0, x1, z0, z1] = before;
    assert_eq!(rect(&rec), [x0, x1 + 2.0 * chunk, z0, z1 + chunk]);
    assert!(!edit::resize_chunks(&mut rec, [0; 4]), "by nothing");
    let sculpted = |rec: &Map| Terrain::from_dict(rec).unwrap().sculpt_cells().len();
    assert!(sculpted(&rec) > 100);
    // Never less than one chunk; the hill is gone with its side.
    assert!(edit::resize_chunks(&mut rec, [0, -9, 0, 0]));
    let b = bounds(&rec);
    assert_eq!(b[0], b[1]);
    assert_eq!(sculpted(&rec), 0);

    let mut rec = hilly();
    let height = |rec: &Map| Terrain::from_dict(rec).unwrap().height_scalar(100.0, -40.0);
    let was = height(&rec);
    assert!(edit::raise_heights(&mut rec, 24.0));
    assert!((height(&rec) - was - 24.0).abs() < 1e-3);
    assert!(edit::scale_heights(&mut rec, 0.5, 10.0));
    let (now, want) = (height(&rec), 10.0 + (was + 24.0 - 10.0) * 0.5);
    assert!((now - want).abs() < 0.1, "{now} for {want}");
}

/// A drag over and back leaves the ground as it was, and an edge stops at
/// a neighbour's.
#[test]
fn a_terrains_edge_stops_at_its_neighbours() {
    let one = hilly();
    let own = Terrain::from_dict(&one).unwrap();
    let mut two = edit::new_terrain("b");
    edit::set_bounds(&mut two, [0, 0, -1, 0]);
    two.insert("offset_x", Value::Float(own.rect()[1] + 2.0 * own.chunk_size));
    let mut level = Map::new();
    level.insert("brushes", Value::Array(vec![]));
    level.insert("things", Value::Array(vec![]));
    level.insert("terrain_data", Value::Object(one.clone()));
    level.insert("additional_terrains", Value::Array(vec![Value::Object(two)]));
    let world = fio_world::World::from_level(&Value::Object(level)).unwrap();
    let r = edit::Resizing::begin(&world, 0).unwrap();
    let pull = |x: f64| r.aim([(0, 1, x), (2, 0, 0.0)], None);
    assert_eq!(pull(1e5), ([0, 2, 0, 0], None));
    let small = pull(-1e5);
    assert_eq!(small.0, [0, -2, 0, 0]);
    assert!(r.record(small.0, None) != one);
    let back = pull(own.rect()[1]);
    assert_eq!(back.0, [0; 4]);
    assert!(r.record(back.0, None) == one);
}
